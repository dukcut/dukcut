//! A scene is resolved to one transparent sprite. Four subpixel samples
//! share an output pixel. Working depth and fragments live for one band.
mod geometry;
mod light;
mod ocean;
mod shadow;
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
    particle: bool,
    material: Option<Paint<'a>>,
    color: Vec3,
    opacity: f32,
    wire: f32,
    line: Vec3,
    texture: Option<&'a Texture>,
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

fn geometry(source: &SceneSource, t: f64) -> (Vec<Triangle>, Vec<Surface<'_>>) {
    let mut triangles = Vec::new();
    let mut surfaces = Vec::new();
    for (index, o) in source.scene.objects.iter().enumerate() {
        let resource = source.resources.get(index);
        let center = pair(&o.position, t).extend(scalar(&o.depth, t));
        let rotation =
            tilt(pair(&o.tilt, t)) * Mat3::from_rotation_z(scalar(&o.rotation, t).to_radians());
        let size = Vec3::from_array(o.size.map(|v| v as f32));
        surfaces.push(Surface {
            particle: o.emitter.is_some(),
            material: o
                .material
                .as_ref()
                .map(|m| Paint::new(m, t, source.scene.time_offset)),
            color: linear(rgb(&o.color, t)),
            opacity: scalar(&o.opacity, t).clamp(0., 1.),
            wire: scalar(&o.wire, t).clamp(0., 1.),
            line: linear(rgb(&o.wire_color, t)),
            texture: resource.and_then(|r| r.texture.as_deref()),
        });
        let clock = t + source.scene.time_offset;
        if let Some(e) = &o.emitter {
            ocean::particles(
                &mut triangles,
                index,
                e,
                clock,
                center,
                size,
                tilt(pair(&source.scene.camera.tilt, t)),
            );
            continue;
        }
        let water = (o.kind == dukcut_core::project::Geometry::Water).then(|| ocean::water(clock));
        let mesh = water
            .as_ref()
            .or_else(|| resource.and_then(|r| r.mesh.as_deref()))
            .or(o.mesh.as_ref());
        let mesh = match mesh {
            Some(m) => m,
            None if o.glb.is_some() => continue,
            None => geometry::primitive(o.kind),
        };
        let vertices: Vec<_> = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(i, &p)| Vertex {
                p: center + rotation * (Vec3::from_array(p) * size),
                n: mesh.normals.get(i).map_or(Vec3::ZERO, |&n| {
                    (rotation * (Vec3::from_array(n) / size)).normalize_or_zero()
                }),
                uv: mesh.uv.get(i).copied().unwrap_or_default().into(),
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
                object: index,
            });
        }
    }
    (triangles, surfaces)
}

struct Screen {
    vertex: [Vertex; 3],
    xy: [Vec2; 3],
    inv_z: Vec3,
    edge_len: Vec3,
    area: f32,
    min: [usize; 2],
    max: [usize; 2],
    object: usize,
}

fn project(source: &SceneSource, t: f64, size: Vec2, world: &[Triangle]) -> Vec<Screen> {
    let camera = &source.scene.camera;
    let eye = pair(&camera.position, t).extend(scalar(&camera.depth, t) - 1.);
    let view = tilt(pair(&camera.tilt, t)).transpose();
    let near = camera.near as f32;
    let focal = size.y * 0.5 / (scalar(&camera.fov, t).clamp(1., 179.).to_radians() * 0.5).tan();
    let mut screen = Vec::new();
    for tri in world {
        let [a, b, c] = tri.vertices.map(|v| v.p);
        if !source.scene.objects[tri.object].double_sided && (b - a).cross(c - a).dot(eye - a) <= 0.
        {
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
            let xy = camera.map(|p| size * 0.5 + p.truncate() * (focal / p.z.max(near)));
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
    let xy = uv.clamp(Vec2::ZERO, Vec2::ONE)
        * Vec2::new((tex.width - 1) as f32, (tex.height - 1) as f32);
    let [x, y] = xy.to_array().map(|v| v as u32);
    let pixel = |i: u32, j: u32| {
        let p = Vec4::from_array(
            tex.rgba[(j.min(tex.height - 1) * tex.width + i.min(tex.width - 1)) as usize]
                .map(f32::from),
        ) / 255.;
        (linear(p.truncate()) * p.w).extend(p.w)
    };
    let row = |j| pixel(x, j).lerp(pixel(x + 1, j), xy.x.fract());
    let p = row(y).lerp(row(y + 1), xy.y.fract());
    (p.truncate() / p.w.max(1e-6)).extend(p.w)
}

impl Screen {
    fn sample(
        &self,
        point: Vec2,
        surface: &Surface<'_>,
        light: &Light,
        limit: f32,
    ) -> Option<(f32, Vec4)> {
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
        let w = weights / sum;
        let [a, b, c] = self.vertex;
        let uv = a.uv * w.x + b.uv * w.y + c.uv * w.z;
        let tex = surface.texture.map_or(Vec4::ONE, |tex| texture(tex, uv));
        let wire = (1.2 - (edges / self.edge_len).min_element()).clamp(0., 1.) * surface.wire;
        let shaded = match &surface.material {
            Some(paint) => {
                let position = a.p * w.x + b.p * w.y + c.p * w.z;
                let normal = (a.n * w.x + b.n * w.y + c.n * w.z).normalize_or_zero();
                paint.shade(light, position, normal, uv, tex.truncate(), surface.color)
            }
            None => surface.color * tex.truncate(),
        };
        let color = shaded.lerp(surface.line, wire);
        let color = light.fog.as_ref().map_or(color, |f| f.scatter(color, z));
        let mut alpha = surface.opacity * tex.w;
        if surface.particle {
            alpha *= (1. - (uv * 2. - Vec2::ONE).length_squared())
                .max(0.)
                .powi(2);
        }
        Some((z, (color * alpha).extend(alpha)))
    }
}

fn band(
    y: usize,
    width: usize,
    pixels: &mut [Vec4],
    triangles: &[Screen],
    surfaces: &[Surface<'_>],
    light: &Light,
) {
    let end = y + pixels.len() / width;
    let mut depth = vec![f32::INFINITY; 4 * pixels.len()];
    let mut samples = vec![Vec4::ZERO; depth.len()];
    let mut transparent = Vec::new();
    for tri in triangles {
        let surface = &surfaces[tri.object];
        if surface.opacity == 0. || tri.max[1] <= y || tri.min[1] >= end {
            continue;
        }
        for j in y.max(tri.min[1])..end.min(tri.max[1]) {
            for i in tri.min[0]..tri.max[0] {
                for k in 0..4 {
                    let index = ((j - y) * width + i) * 4 + k;
                    let point = Vec2::new(
                        i as f32 + 0.25 + (k % 2) as f32 * 0.5,
                        j as f32 + 0.25 + (k / 2) as f32 * 0.5,
                    );
                    if let Some((z, color)) = tri.sample(point, surface, light, depth[index]) {
                        if color.w >= 1. {
                            depth[index] = z;
                            samples[index] = color;
                        } else if color.w > 0. {
                            transparent.push((index, z, color));
                        }
                    }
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

pub fn draw(source: &SceneSource, local: f64, (w, h): (u32, u32)) -> Sprite {
    let (world, surfaces) = geometry(source, local);
    let light = Light::new(&source.scene, local, &world, &surfaces);
    let screen = project(source, local, Vec2::new(w as f32, h as f32), &world);
    let mut pixels = vec![Vec4::ZERO; w as usize * h as usize];
    pixels
        .par_chunks_mut(w as usize * 16)
        .enumerate()
        .for_each(|(i, chunk)| band(i * 16, w as usize, chunk, &screen, &surfaces, &light));
    if let Some(fog) = &light.fog {
        fog.background(&mut pixels, w, h);
    }
    light::glow(&mut pixels, w as usize, light.bloom);
    let (color, alpha): (Vec<_>, Vec<_>) = pixels
        .into_iter()
        .map(|p| {
            let rgb = srgb(p.truncate() / p.w.max(1e-8));
            (
                rgb_to_yuv709((rgb * 255.).to_array()),
                (p.w * 255.).round() as u8,
            )
        })
        .unzip();
    Sprite::from_colors_dithered(w, h, &color, alpha, [16., 128., 128.])
}
