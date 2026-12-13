//! A scene is resolved to one transparent sprite. Four subpixel samples
//! share an output pixel. Working depth and fragments live for one band.
mod environment;
mod geometry;
mod light;
mod ocean;
mod physics;
mod probes;
mod refine;
mod rig;
mod shadow;
mod trace;
use crate::{gradient::rgb_to_yuv709, text::Sprite};
use dukcut_core::{
    project::{Animated, Color},
    timeline::{SceneSource, Texture},
};
use glam::{Mat3, Vec2, Vec3, Vec4};
use light::{Light, Paint, linear, srgb};
use rayon::prelude::*;

#[derive(Clone, Copy, Default)]
struct Vertex {
    p: Vec3,
    n: Vec3,
    uv: Vec2,
}

struct Triangle {
    vertices: [Vertex; 3],
    object: usize,
}
struct Surface<'a> {
    double_sided: bool,
    particle: bool,
    material: Option<Paint<'a>>,
    color: Vec3,
    opacity: f32,
    wire: f32,
    line: Vec3,
    texture: Option<&'a Texture>,
    normal_map: Option<&'a Texture>,
}

fn scalar(value: &Animated<f64>, time: f64) -> f32 {
    value.at(time).unwrap_or_default() as f32
}
fn pair(value: &Animated<[f64; 2]>, time: f64) -> Vec2 {
    Vec2::from_array(value.at(time).unwrap_or_default().map(|x| x as f32))
}
fn rgb(value: &Animated<Color>, time: f64) -> Vec3 {
    Vec3::from_array(value.at(time).unwrap().0.map(f32::from)) / 255.
}
fn tilt(a: Vec2) -> Mat3 {
    Mat3::from_rotation_y(a.y.to_radians()) * Mat3::from_rotation_x(a.x.to_radians())
}

struct Placement {
    objects: Vec<(Vec3, Mat3)>,
    camera: Mat3,
    center_eye: Vec3,
    eye: Vec3,
    fov: f32,
    lens_shift: Vec2,
}
fn object_poses(source: &SceneSource, t: f64) -> Vec<(Vec3, Mat3)> {
    let scene = &source.scene;
    let mut objects: Vec<(Vec3, Mat3)> = Vec::new();
    for o in &scene.objects {
        let center = pair(&o.position, t).extend(scalar(&o.depth, t));
        let rotation =
            tilt(pair(&o.tilt, t)) * Mat3::from_rotation_z(scalar(&o.rotation, t).to_radians());
        objects.push(o.parent.map_or((center, rotation), |i| {
            let (p, r) = objects[i];
            (p + r * center, r * rotation)
        }));
    }
    objects
}

fn placement(source: &SceneSource, t: f64, pupil: Vec2) -> Placement {
    let scene = &source.scene;
    let objects = object_poses(source, t);
    let c = &scene.camera;
    let sample = c.sample(t).expect("validated camera");
    let mut eye =
        Vec2::from_array(sample.position.map(|x| x as f32)).extend(sample.depth as f32 - 1.);
    let mut angles = Vec2::from_array(sample.tilt.map(|x| x as f32));
    if let Some(f) = &scene.follow {
        let mut target = objects[f.target].0;
        if f.lag > 0. {
            // Integrate four time constants independently of frame order and fps.
            let mut weight = 1.;
            for k in 1..=16 {
                let age = k as f64 * 0.25;
                let w = (-age).exp() as f32;
                target += object_poses(source, t - age * f.lag)[f.target].0 * w;
                weight += w;
            }
            target /= weight;
        }
        let d = target - eye;
        // A target behind the camera is projected onto the near plane.
        // This keeps the yaw continuous when crossing the rear axis.
        let z = d.z.max(c.near as f32).max(1e-5);
        let pitch = (-d.y).atan2(d.x.hypot(z)).to_degrees();
        let yaw = d.x.atan2(z).to_degrees();
        let limit = Vec2::splat(f.limit as f32);
        angles += Vec2::new(pitch, yaw).clamp(-limit, limit);
    }
    let camera = tilt(angles);
    let center_eye = eye;
    let mut lens_shift = Vec2::ZERO;
    if let Some(f) = &scene.focus {
        let distance = match f.target {
            Some(i) => camera.z_axis.dot(objects[i].0 - eye),
            None => scalar(f.distance.as_ref().expect("validated focus"), t),
        }
        .max(c.near as f32)
        .max(1e-5);
        // One world unit is a metre. Offset the frustum to keep the focus plane stationary.
        let shift =
            pupil * (sample.focal_mm as f32 * 0.0005 / scalar(&f.f_stop, t).clamp(0.5, 128.));
        eye += camera * shift.extend(0.);
        lens_shift = shift / distance;
    }
    Placement {
        center_eye,
        objects,
        camera,
        eye,
        lens_shift,
        fov: sample.fov as f32,
    }
}

/// Reuse only the most recent immutable source in this compositor. Nothing
/// depends on the order of calls or on another worker's previous frames.
#[derive(Default)]
pub struct Cache<'a> {
    source: Option<&'a SceneSource>,
    poses: Vec<(Vec3, Mat3)>,
    parts: Vec<PartKey>,
    world: Vec<Triangle>,
    lighting: light::Cache,
    sheets: std::collections::HashMap<usize, physics::Sheet>,
}

#[derive(PartialEq)]
struct PartKey {
    object: usize,
    copy: usize,
    part: usize,
    proxy: bool,
    opaque: bool,
}

fn geometry<'a>(
    source: &'a SceneSource,
    t: f64,
    pose: &Placement,
    canvas: Vec2,
    reuse: bool,
    sheets: &mut std::collections::HashMap<usize, physics::Sheet>,
) -> (Vec<Triangle>, Vec<Surface<'a>>, Vec<PartKey>) {
    let mut parts_used = Vec::new();
    let mut triangles = Vec::new();
    let mut surfaces = Vec::new();
    let camera = &source.scene.camera;
    let eye = pose.eye;
    let tan_y = (pose.fov.to_radians() * 0.5).tan();
    let tan_x = tan_y * canvas.x / canvas.y;
    let shadows =
        source.scene.objects.iter().any(|o| {
            o.material
                .as_ref()
                .is_some_and(|m| scalar(&m.transmission, t) > 0.)
        }) || source.scene.lighting.as_ref().is_some_and(|l| {
            l.shadows || l.indirect.is_some() || l.points.iter().any(|p| p.shadows)
        });
    for (index, o) in source.scene.objects.iter().enumerate() {
        let (origin, basis) = pose.objects[index];
        // One conservative local bounding radius for all copies of this mesh.
        let diameter = o.lod.as_ref().map(|_| {
            o.mesh.as_ref().map_or(1., |m| {
                2. * m
                    .vertices
                    .iter()
                    .map(|v| Vec3::from(*v).length_squared())
                    .fold(0., f32::max)
                    .sqrt()
            })
        });
        for copy in 0..o.instances.len().max(1) {
            let mut size = Vec3::from_array(o.size.map(|v| v as f32));
            let (center, rotation) = if let Some(instance) = o.instances.get(copy) {
                size *= Vec3::from_array(instance.scale.map(|v| v as f32));
                (
                    origin
                        + basis
                            * physics::offset(
                                instance.offset,
                                instance.spring.as_ref(),
                                t + source.scene.time_offset,
                            ),
                    basis * Mat3::from_rotation_y(instance.yaw.to_radians() as f32),
                )
            } else {
                (origin, basis)
            };
            let mut proxy = None;
            if let (Some(lod), Some(diameter)) = (&o.lod, diameter) {
                let depth = pose.camera.z_axis.dot(center - pose.center_eye);
                let extent = if o.kind == dukcut_core::project::Geometry::Plane {
                    size.x.max(size.y)
                } else {
                    size.max_element()
                };
                let pixels =
                    diameter * extent * canvas.y / (2. * tan_y * depth.max(camera.near as f32));
                if pixels < lod.min_pixels as f32 {
                    continue;
                }
                if pixels < lod.simplify_below as f32 {
                    static LOW: std::sync::LazyLock<dukcut_core::project::Mesh> =
                        std::sync::LazyLock::new(|| geometry::sphere(12, 6));
                    proxy = Some(match &lod.proxy {
                        Some(mesh) => mesh,
                        None => &*LOW,
                    });
                }
            }
            let mut visibility = 1.;
            if let Some(range) = &o.visibility {
                // All aperture samples use the optical centre for detail selection.
                let d = f64::from(pose.center_eye.distance(center));
                if d < range.near || d >= range.far {
                    continue;
                }
                if range.fade > 0. {
                    let edge = if range.near == 0. {
                        range.far - d
                    } else {
                        (d - range.near).min(range.far - d)
                    };
                    let u = (edge / range.fade).clamp(0., 1.) as f32;
                    visibility = u * u * (3. - 2. * u);
                    if visibility == 0. {
                        continue;
                    }
                }
            }
            // Keep off-camera shadow casters and geometry without a known unit bound.
            if !shadows
                && o.deform.is_none()
                && o.cloth.is_none()
                && proxy.is_none()
                && source.scene.focus.is_none()
                && matches!(
                    o.kind,
                    dukcut_core::project::Geometry::Sphere
                        | dukcut_core::project::Geometry::Plane
                        | dukcut_core::project::Geometry::Box
                )
            {
                let p = pose.camera.transpose() * (center - eye);
                let radius = size.length() * 0.5 + 1e-5;
                if p.z + radius < camera.near as f32
                    || p.x.abs() - p.z * tan_x > radius * tan_x.hypot(1.)
                    || p.y.abs() - p.z * tan_y > radius * tan_y.hypot(1.)
                {
                    continue;
                }
            }
            let parts = source
                .resources
                .get(index)
                .map_or(&[][..], |r| r.parts.as_slice());
            for part in 0..parts.len().max(1) {
                let resource = parts.get(part);
                let [r, g, b, a] = resource.and_then(|r| r.tint).unwrap_or([1.; 4]);
                let id = surfaces.len();

                surfaces.push(Surface {
                    double_sided: o.double_sided || resource.is_some_and(|r| r.double_sided),
                    particle: o.emitter.is_some(),
                    material: o
                        .material
                        .as_ref()
                        .or_else(|| resource.and_then(|r| r.pbr.as_ref()))
                        .map(|m| {
                            Paint::new(
                                m,
                                t,
                                source.scene.time_offset,
                                resource.and_then(|r| r.metallic_roughness.as_deref()),
                            )
                        }),
                    color: linear(rgb(&o.color, t)) * Vec3::new(r, g, b),
                    opacity: scalar(&o.opacity, t).clamp(0., 1.) * a * visibility,
                    wire: scalar(&o.wire, t).clamp(0., 1.),
                    line: linear(rgb(&o.wire_color, t)),
                    texture: resource.and_then(|r| r.texture.as_deref()),
                    normal_map: resource.and_then(|r| r.normal_map.as_deref()),
                });
                parts_used.push(PartKey {
                    object: index,
                    copy,
                    part,
                    proxy: proxy.is_some(),
                    opaque: surfaces[id].opacity >= 1.,
                });
                if reuse {
                    continue;
                }
                let clock = t + source.scene.time_offset;
                if let Some(e) = &o.emitter {
                    ocean::particles(&mut triangles, id, e, clock, center, size, pose.camera);
                    continue;
                }
                let water =
                    (o.kind == dukcut_core::project::Geometry::Water).then(|| ocean::water(clock));
                let sheet = o
                    .cloth
                    .as_ref()
                    .map(|c| sheets.entry(index).or_default().sample(c, clock));
                let mesh = proxy
                    .or(sheet.as_ref())
                    .or(water.as_ref())
                    .or_else(|| resource.and_then(|r| r.mesh.as_deref()))
                    .or(o.mesh.as_ref());
                let mesh = match mesh {
                    Some(m) => m,
                    None if o.glb.is_some() => continue,
                    None => geometry::primitive(o.kind),
                };
                let skin = resource
                    .and_then(|r| r.rig.as_ref())
                    .map(|rig| rig::Skin::new(rig, o.action.as_ref(), t, clock));
                let warp = o.deform.as_ref().map(|d| geometry::Warp::new(d, t));
                let vertices: Vec<_> = mesh
                    .vertices
                    .iter()
                    .enumerate()
                    .map(|(i, &p)| {
                        let p = Vec3::from(p);
                        let n = mesh
                            .normals
                            .get(i)
                            .copied()
                            .map(Vec3::from)
                            .unwrap_or_default();
                        let (p, n) = skin.as_ref().map_or((p, n), |s| s.deform(i, p, n));
                        let (p, n) = warp.as_ref().map_or((p, n), |w| w.apply(p, n));
                        Vertex {
                            p: center + rotation * (p * size),
                            n: (rotation * (n / size)).normalize_or_zero(),
                            uv: mesh.uv.get(i).copied().unwrap_or_default().into(),
                        }
                    })
                    .collect();
                for indices in &mesh.triangles {
                    let mut points = indices.map(|i| vertices[i as usize]);
                    let [a, b, c] = points.map(|v| v.p);
                    let face = (b - a).cross(c - a).normalize_or_zero();
                    if face == Vec3::ZERO {
                        continue;
                    }
                    for v in &mut points {
                        if v.n == Vec3::ZERO {
                            v.n = face;
                        }
                    }
                    triangles.push(Triangle {
                        vertices: points,
                        object: id,
                    });
                }
            }
        }
    }
    (triangles, surfaces, parts_used)
}

struct Screen {
    triangle: usize,
    vertex: [Vertex; 3],
    xy: [Vec2; 3],
    inv_z: Vec3,
    edge_len: Vec3,
    area: f32,
    min: [usize; 2],
    max: [usize; 2],
    object: usize,
}

fn project(
    source: &SceneSource,
    pose: &Placement,
    size: Vec2,
    world: &[Triangle],
    surfaces: &[Surface<'_>],
) -> Vec<Screen> {
    let view = pose.camera.transpose();
    let camera = &source.scene.camera;
    let eye = pose.eye;

    let near = camera.near as f32;
    let focal = size.y * 0.5 / (pose.fov.to_radians() * 0.5).tan();
    let mut screen = Vec::new();
    for (triangle, tri) in world.iter().enumerate() {
        let [a, b, c] = tri.vertices.map(|v| v.p);
        if !surfaces[tri.object].double_sided && (b - a).cross(c - a).dot(eye - a) <= 0. {
            continue;
        }
        // Sutherland-Hodgman at the near plane in camera space. Keep world
        // coordinates and attributes for perspective-correct interpolation.
        let depth = |v: Vertex| (view * (v.p - eye)).z;
        let mut polygon = [Vertex::default(); 4];
        let mut count = 0;
        let mut prev = tri.vertices[2];
        for next in tri.vertices {
            let (d, e) = (depth(prev), depth(next));
            if (d >= near) != (e >= near) {
                let k = (near - d) / (e - d);
                polygon[count] = Vertex {
                    p: prev.p.lerp(next.p, k),
                    n: prev.n.lerp(next.n, k),
                    uv: prev.uv.lerp(next.uv, k),
                };
                count += 1;
            }
            if e >= near {
                polygon[count] = next;
                count += 1;
            }
            prev = next;
        }
        for i in 2..count {
            let vertex = [polygon[0], polygon[i - 1], polygon[i]];
            let camera = vertex.map(|v| view * (v.p - eye));
            let xy = camera.map(|p| {
                size * 0.5 + pose.lens_shift * focal + p.truncate() * (focal / p.z.max(near))
            });
            let [a, b, c] = xy;
            let area = (b - a).perp_dot(c - a);
            if !area.is_finite() || area.abs() < 1e-6 {
                continue;
            }
            let min = a
                .min(b)
                .min(c)
                .max(Vec2::ZERO)
                .to_array()
                .map(|v| v as usize);
            let max = a
                .max(b)
                .max(c)
                .ceil()
                .min(size)
                .to_array()
                .map(|v| v as usize);
            if min[0] >= max[0] || min[1] >= max[1] {
                continue;
            }
            screen.push(Screen {
                triangle,
                vertex,
                xy,
                inv_z: camera.map(|p| 1. / p.z.max(near)).into(),
                edge_len: Vec3::new((b - c).length(), (c - a).length(), (a - b).length()),
                area,
                min,
                max,
                object: tri.object,
            });
        }
    }
    screen
}

fn texture(tex: &Texture, uv: Vec2) -> Vec4 {
    let p = bilinear(tex, uv, |p| (linear(p.truncate()) * p.w).extend(p.w));
    (p.truncate() / p.w.max(1e-6)).extend(p.w)
}

fn bilinear(tex: &Texture, uv: Vec2, decode: impl Fn(Vec4) -> Vec4) -> Vec4 {
    let xy = uv.clamp(Vec2::ZERO, Vec2::ONE)
        * Vec2::new((tex.width - 1) as f32, (tex.height - 1) as f32);
    let [x, y] = xy.to_array().map(|v| v as u32);
    let pixel = |i: u32, j: u32| {
        let p = Vec4::from_array(
            tex.rgba[(j.min(tex.height - 1) * tex.width + i.min(tex.width - 1)) as usize]
                .map(f32::from),
        ) / 255.;
        decode(p)
    };
    let row = |j| pixel(x, j).lerp(pixel(x + 1, j), xy.x.fract());
    row(y).lerp(row(y + 1), xy.y.fract())
}

impl Screen {
    fn hit(&self, point: Vec2, limit: f32) -> Option<(f32, Vec3)> {
        let [a, b, c] = self.xy;
        let mut edges = Vec3::ZERO;
        for (i, (p, q)) in [(b, c), (c, a), (a, b)].into_iter().enumerate() {
            let delta = (q - p) * self.area.signum();
            let d = delta.perp_dot(point - p);
            // Half-open edges ensure adjacent transparent faces cover a sample once.
            if d < 0. || (d == 0. && (delta.y < 0. || (delta.y == 0. && delta.x < 0.))) {
                return None;
            }
            edges[i] = d;
        }
        let weights = edges * self.inv_z;
        let sum = weights.element_sum();
        let z = self.area.abs() / sum;
        if z >= limit {
            return None;
        }
        Some((z, edges))
    }

    fn shade(&self, z: f32, edges: Vec3, surface: &Surface<'_>, light: &Light) -> Vec4 {
        let weights = edges * self.inv_z;
        let w = weights / weights.element_sum();
        let [a, b, c] = self.vertex;
        let uv = a.uv * w.x + b.uv * w.y + c.uv * w.z;
        let tex = surface.texture.map_or(Vec4::ONE, |tex| texture(tex, uv));
        let wire = (1.2 - (edges / self.edge_len).min_element()).clamp(0., 1.) * surface.wire;
        let shaded = match &surface.material {
            Some(paint) => {
                let position = a.p * w.x + b.p * w.y + c.p * w.z;
                let normal = (a.n * w.x + b.n * w.y + c.n * w.z).normalize_or_zero();
                let normal = surface
                    .normal_map
                    .map_or(normal, |map| mapped_normal(map, uv, normal, self.vertex));
                paint.shade(
                    light,
                    position,
                    normal,
                    uv,
                    tex.truncate(),
                    (surface.color, self.triangle, &self.vertex),
                )
            }
            None => surface.color * tex.truncate(),
        };
        let color = shaded.lerp(surface.line, wire);
        let color = light.fog.as_ref().map_or(color, |f| f.scatter(color, z));
        let color = if light.has_sky() {
            light.haze(color, a.p * w.x + b.p * w.y + c.p * w.z)
        } else {
            color
        };
        let mut alpha = surface.opacity * tex.w;
        if surface.particle {
            alpha *= (1. - (uv * 2. - Vec2::ONE).length_squared())
                .max(0.)
                .powi(2);
        }
        (color * alpha).extend(alpha)
    }
}

// Reconstruct the tangent frame from the projected triangle's world vertices.
// Mirrored UVs reverse handedness. Degenerate charts keep the geometric normal.
fn tangent_frame(n: Vec3, [a, b, c]: [Vertex; 3]) -> Option<(Vec3, Vec3)> {
    let (du, dv) = (b.uv - a.uv, c.uv - a.uv);
    let det = du.perp_dot(dv);
    if det.abs() < 1e-10 {
        return None;
    }
    let (ab, ac) = (b.p - a.p, c.p - a.p);
    let t = (ab * dv.y - ac * du.y) * det.signum();
    let t = (t - n * n.dot(t)).normalize_or_zero();
    if t == Vec3::ZERO {
        return None;
    }
    let b = n.cross(t);
    let b = b * b.dot((ac * du.x - ab * dv.x) * det.signum()).signum();
    Some((t, b))
}
fn mapped_normal(map: &Texture, uv: Vec2, n: Vec3, vertices: [Vertex; 3]) -> Vec3 {
    let Some((t, b)) = tangent_frame(n, vertices) else {
        return n;
    };
    let sample = bilinear(map, uv, |p| p).truncate() * 2. - Vec3::ONE;
    (t * sample.x + b * sample.y + n * sample.z)
        .try_normalize()
        .unwrap_or(n)
}

fn band(
    (pixel_shading, active): (bool, &[bool]),
    y: usize,
    width: usize,
    pixels: &mut [Vec4],
    triangles: &[&Screen],
    surfaces: &[Surface<'_>],
    light: &Light,
) {
    let end = y + pixels.len() / width;
    let mut depth = vec![f32::INFINITY; 4 * pixels.len()];
    let mut samples = vec![Vec4::ZERO; depth.len()];
    let mut transparent = Vec::new();
    // Resolve depth before expensive material programs. Alpha textures and
    // particles still need per-sample coverage during the first pass.
    let mut owner = vec![usize::MAX; depth.len()];
    let mut bary = vec![Vec3::ZERO; depth.len()];
    for (id, tri) in triangles.iter().enumerate() {
        let surface = &surfaces[tri.object];
        if surface.opacity == 0. || tri.max[1] <= y || tri.min[1] >= end {
            continue;
        }
        for j in y.max(tri.min[1])..end.min(tri.max[1]) {
            for i in tri.min[0]..tri.max[0] {
                if !active.is_empty() && !active[j * width + i] {
                    continue;
                }
                for k in 0..4 {
                    let index = ((j - y) * width + i) * 4 + k;
                    let point = Vec2::new(
                        i as f32 + 0.25 + (k % 2) as f32 * 0.5,
                        j as f32 + 0.25 + (k / 2) as f32 * 0.5,
                    );
                    if let Some((z, edges)) = tri.hit(point, depth[index]) {
                        if surface.opacity == 1. && surface.texture.is_none() && !surface.particle {
                            depth[index] = z;
                            owner[index] = id;
                            bary[index] = edges;
                            continue;
                        }
                        let color = tri.shade(z, edges, surface, light);
                        if color.w >= 1. {
                            depth[index] = z;
                            owner[index] = usize::MAX;
                            samples[index] = color;
                        } else if color.w > 0. {
                            transparent.push((index, z, color));
                        }
                    }
                }
            }
        }
    }
    for i in (0..depth.len()).step_by(4) {
        let id = owner[i];
        if pixel_shading && id != usize::MAX && owner[i + 1..i + 4].iter().all(|&v| v == id) {
            let tri = triangles[id];
            let edges = (bary[i] + bary[i + 1] + bary[i + 2] + bary[i + 3]) * 0.25;
            let z = tri.area.abs() / (edges * tri.inv_z).element_sum();
            let color = tri.shade(z, edges, &surfaces[tri.object], light);
            samples[i..i + 4].fill(color);
        } else {
            for j in i..i + 4 {
                if owner[j] != usize::MAX {
                    let tri = triangles[owner[j]];
                    samples[j] = tri.shade(depth[j], bary[j], &surfaces[tri.object], light);
                }
            }
        }
    }
    transparent.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    for (index, z, color) in transparent {
        if z < depth[index] {
            samples[index] = color + samples[index] * (1. - color.w);
        }
    }
    for (pixel, s) in pixels.iter_mut().zip(samples.as_chunks::<4>().0) {
        *pixel = (s[0] + s[1] + s[2] + s[3]) * 0.25;
    }
}

fn moment<'a>(
    cache: &mut Cache<'a>,
    source: &'a SceneSource,
    local: f64,
    (w, h): (u32, u32),
    pupil: Vec2,
    jitter: Vec2,
    refinement: Option<&mut refine::Refinement>,
) -> Vec<Vec4> {
    let mut pose = placement(source, local, pupil);
    let focal = h as f32 * 0.5 / (pose.fov.to_radians() * 0.5).tan();
    pose.lens_shift += jitter / focal;
    let canvas = Vec2::new(w as f32, h as f32);
    let same = cache.source.is_some_and(|s| std::ptr::eq(s, source));
    if !same {
        cache.sheets.clear();
    }
    let reuse = same
        && cache.poses == pose.objects
        && !source.scene.objects.iter().any(|o| {
            o.action.is_some()
                || o.deform.is_some()
                || o.cloth.is_some()
                || o.instances.iter().any(|i| i.spring.is_some())
                || o.emitter.is_some()
                || o.kind == dukcut_core::project::Geometry::Water
        });
    // Resolve camera-dependent LOD, coverage and culling even on a warm cache.
    let (mut world, mut surfaces, mut parts) =
        geometry(source, local, &pose, canvas, reuse, &mut cache.sheets);
    if !reuse || cache.parts != parts {
        if reuse {
            (world, surfaces, parts) =
                geometry(source, local, &pose, canvas, false, &mut cache.sheets);
        }
        cache.source = Some(source);
        cache.poses.clone_from(&pose.objects);
        cache.parts = parts;
        cache.world = world;
        cache.lighting = light::Cache::default();
    }
    let light = Light::new(
        source,
        local,
        pose.eye,
        &cache.world,
        &surfaces,
        &mut cache.lighting,
    );
    let screen = project(source, &pose, canvas, &cache.world, &surfaces);
    // Distribute once, preserving submission order. Limit references for
    // scenes containing very large overlapping triangles.
    const ROWS: usize = 16;
    let mut bins = vec![Vec::new(); (h as usize).div_ceil(ROWS)];
    let mut wide = Vec::new();
    let references: usize = screen
        .iter()
        .map(|tri| tri.max[1].div_ceil(ROWS) - tri.min[1] / ROWS)
        .sum();
    if references > 4_000_000 {
        wide.extend(&screen);
    } else {
        for tri in &screen {
            for bin in &mut bins[tri.min[1] / ROWS..tri.max[1].div_ceil(ROWS)] {
                bin.push(tri);
            }
        }
    }
    let active = refinement
        .as_deref()
        .map_or(&[][..], refine::Refinement::mask);
    let mut pixels = vec![Vec4::ZERO; w as usize * h as usize];
    pixels
        .par_chunks_mut(w as usize * ROWS)
        .enumerate()
        .for_each(|(i, chunk)| {
            let start = i * ROWS * w as usize;
            if !active.is_empty() && !active[start..start + chunk.len()].contains(&true) {
                return;
            }
            band(
                (source.scene.pixel_shading, active),
                i * ROWS,
                w as usize,
                chunk,
                if wide.is_empty() { &bins[i] } else { &wide },
                &surfaces,
                &light,
            )
        });
    if light.has_sky() {
        let focal = h as f32 * 0.5 / (pose.fov.to_radians() * 0.5).tan();
        let center = Vec2::new(w as f32, h as f32) * 0.5 + pose.lens_shift * focal;
        pixels
            .par_chunks_mut(w as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, p) in row.iter_mut().enumerate() {
                    if p.w >= 1. || (!active.is_empty() && !active[y * w as usize + x]) {
                        continue;
                    }
                    let xy = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - center;
                    let ray = pose.camera * xy.extend(focal).normalize();
                    *p = (p.truncate() + light.background(ray) * (1. - p.w)).extend(1.);
                }
            });
    }
    if let Some(fog) = &light.fog {
        fog.background(&mut pixels, w, h);
    }
    let lighting = source.scene.lighting.as_ref();
    let gain = lighting.map_or(1., |l| scalar(&l.exposure, local).clamp(-20., 20.).exp2());
    if gain != 1. {
        for p in &mut pixels {
            *p *= Vec4::new(gain, gain, gain, 1.);
        }
    }
    if let Some(state) = refinement {
        state.resolve(
            &mut pixels,
            w as usize,
            source.scene.temporal_tolerance as f32,
        );
    }
    let threshold = lighting.map_or(1., |l| scalar(&l.bloom_threshold, local).clamp(0., 16.));
    light::glow(&mut pixels, w as usize, light.bloom, threshold);
    pixels
}

/// Lower tessellation for draft passes only. Keep wireframe topology intact.
pub fn draft_spheres(source: &mut SceneSource, short_side: u32) {
    use dukcut_core::project::{Animated, Geometry};
    use std::sync::Arc;
    let shape = std::sync::LazyLock::new(|| {
        Arc::new(if short_side <= 360 {
            geometry::sphere(20, 10)
        } else {
            geometry::sphere(32, 16)
        })
    });
    for (object, resource) in source.scene.objects.iter().zip(&mut source.resources) {
        if object.kind == Geometry::Sphere
            && object.wire == Animated::Fixed(0.)
            && let Some(part) = resource.parts.first_mut()
        {
            part.mesh = Some(Arc::clone(&shape));
            resource.digest ^= if short_side <= 360 {
                0x445241465431
            } else {
                0x445241465432
            };
        }
    }
}

pub fn draw(source: &SceneSource, local: f64, (w, h): (u32, u32), exposure: f64) -> Sprite {
    Cache::default().draw(source, local, (w, h), exposure)
}
// Map a uniform disk onto equal-area triangles of a regular aperture.
fn aperture(p: Vec2, blades: u8) -> Vec2 {
    if blades == 0 || p == Vec2::ZERO {
        return p;
    }
    let angle = std::f32::consts::TAU / blades as f32;
    let sector = p.to_angle() / angle;
    let start = sector.floor() * angle;
    Vec2::from_angle(start).lerp(Vec2::from_angle(start + angle), sector - sector.floor())
        * p.length()
}

fn subpixel(i: usize, count: usize) -> Vec2 {
    // Symmetric offsets within one cell of the 2x2 coverage grid.
    if i / 2 == count / 2 {
        return Vec2::ZERO;
    }
    let pair = i / 2;
    let r = ((pair as f32 + 0.5) / (count / 2) as f32).sqrt();
    Vec2::from_angle(std::f32::consts::FRAC_PI_4 + pair as f32 * 2.3999631)
        * r
        * if i.is_multiple_of(2) { 0.25 } else { -0.25 }
}

impl<'a> Cache<'a> {
    pub fn draw(
        &mut self,
        source: &'a SceneSource,
        local: f64,
        (w, h): (u32, u32),
        exposure: f64,
    ) -> Sprite {
        let lens = source
            .scene
            .focus
            .as_ref()
            .map_or(1, |f| f.samples as usize);
        let times = if exposure > 0. { 4 } else { 1 };
        let temporal = source.scene.temporal_samples as usize;
        let count = if temporal == 0 {
            lens * times
        } else {
            temporal.max(lens)
        };
        let blades = source.scene.focus.as_ref().map_or(0, |f| f.blades);
        let mut refinement =
            (source.scene.temporal_tolerance > 0. && count > 2).then(refine::Refinement::default);
        let mut sample = |i: usize| {
            // Visit both ends of the shutter first. Keep each time paired
            // with its original lens and subpixel position on moving edges.
            let shutter = if refinement.is_some() && !i.is_multiple_of(2) {
                count - 1 - i / 2
            } else if refinement.is_some() {
                i / 2
            } else {
                i
            };
            let (j, lens, time, jitter) = if temporal == 0 {
                (
                    i % lens,
                    lens,
                    (i / lens) as f64 / times as f64 + 0.5 / times as f64,
                    Vec2::ZERO,
                )
            } else {
                let lens_count = if lens == 1 { 1 } else { count };
                (
                    shutter % lens_count,
                    lens_count,
                    (shutter as f64 + 0.5) / count as f64,
                    subpixel(shutter, count),
                )
            };
            // Opposite pairs cancel centroid drift. Odd counts include the centre.
            let pupil = if j / 2 == lens / 2 {
                Vec2::ZERO
            } else {
                let r = ((j / 2) as f32 + 0.5) / (lens / 2) as f32;
                Vec2::from_angle((j / 2) as f32 * 2.3999631)
                    * r.sqrt()
                    * if j.is_multiple_of(2) { 1. } else { -1. }
            };
            moment(
                self,
                source,
                (local + exposure * (time - 0.5)).max(0.),
                (w, h),
                aperture(pupil, blades),
                jitter,
                refinement.as_mut(),
            )
        };
        let mut pixels = sample(0);
        if count > 1 {
            for i in 1..count {
                pixels
                    .par_iter_mut()
                    .zip(sample(i))
                    .for_each(|(p, q)| *p += q);
            }
            pixels.par_iter_mut().for_each(|p| *p /= count as f32);
        }
        let rolloff = source
            .scene
            .lighting
            .as_ref()
            .map_or(0., |l| scalar(&l.highlight_rolloff, local).clamp(0., 1.));
        let (color, alpha): (Vec<_>, Vec<_>) = pixels
            .into_par_iter()
            .map(|p| {
                let rgb = srgb(light::rolloff(p.truncate() / p.w.max(1e-8), rolloff));
                (
                    rgb_to_yuv709((rgb * 255.).to_array()),
                    (p.w * 255.).round() as u8,
                )
            })
            .unzip();
        Sprite::from_colors_dithered(w, h, &color, alpha, [16., 128., 128.])
    }
}

#[cfg(test)]
mod sampling_tests {
    use super::*;

    #[test]
    fn jitter_is_centered_and_polygon_edges_follow_the_blade_count() {
        for count in 2..=32 {
            let offsets: Vec<_> = (0..count).map(|i| subpixel(i, count)).collect();
            assert_eq!(offsets.iter().sum::<Vec2>(), Vec2::ZERO);
            assert!(offsets.iter().all(|p| p.length() <= 0.25));
        }
        let diagonal = Vec2::ONE.normalize();
        assert_eq!(aperture(diagonal, 0), diagonal);
        assert!(aperture(diagonal, 4).abs_diff_eq(Vec2::splat(0.5), 1e-6));
        assert!(aperture(-diagonal, 4).abs_diff_eq(Vec2::splat(-0.5), 1e-6));
    }
}
