//! A clip whose objects share a camera and depth buffer.
use super::{Animated, Camera, Color, fixed_one, fixed_origin, fixed_zero, is_default, white};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// Linear RGBA tolerance for selective shutter and lens sampling, 0–1. Zero disables.
    #[serde(default, skip_serializing_if = "is_default")]
    pub temporal_tolerance: f64,
    /// Joint shutter and subpixel samples. 0 disables, 2–16 enables.
    #[serde(default, skip_serializing_if = "is_default")]
    pub temporal_samples: u8,
    #[serde(default)]
    pub pixel_shading: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<super::Focus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    #[serde(default)]
    pub time_offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog: Option<Fog>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<super::Lighting>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub camera: Camera,
    pub objects: Vec<Object3d>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DistanceRange {
    pub near: f64,
    pub far: f64,
    #[serde(default)]
    pub fade: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spring: Option<Spring>,
    pub offset: [f64; 3],
    #[serde(default = "unit")]
    pub scale: [f64; 3],
    #[serde(default)]
    pub yaw: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lod {
    #[serde(default)]
    pub min_pixels: f64,
    #[serde(default)]
    pub simplify_below: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<Mesh>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Deform {
    #[serde(default = "fixed_zero")]
    pub twist: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub amplitude: Animated<f64>,
    #[serde(default = "fixed_one")]
    pub frequency: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub phase: Animated<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Object3d {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloth: Option<Cloth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deform: Option<Deform>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<Instance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod: Option<Lod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_roughness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<DistanceRange>,
    pub kind: Geometry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emitter: Option<Emitter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<super::Material>,
    #[serde(default = "unit")]
    pub size: [f64; 3],
    #[serde(default = "fixed_origin")]
    pub position: Animated<[f64; 2]>,
    #[serde(default = "fixed_zero")]
    pub depth: Animated<f64>,
    #[serde(default = "fixed_origin")]
    pub tilt: Animated<[f64; 2]>,
    #[serde(default = "fixed_zero")]
    pub rotation: Animated<f64>,
    #[serde(default = "white")]
    pub color: Animated<Color>,
    #[serde(default = "fixed_one")]
    pub opacity: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub wire: Animated<f64>,
    #[serde(default = "white")]
    pub wire_color: Animated<Color>,
    #[serde(default)]
    pub double_sided: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<Mesh>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
}
fn unit() -> [f64; 3] {
    [1.; 3]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Geometry {
    Sphere,
    Box,
    Plane,
    Mesh,
    Glb,
    Water,
    Particles,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    #[serde(default)]
    pub normals: Vec<[f32; 3]>,
    #[serde(default)]
    pub uv: Vec<[f32; 2]>,
}

impl Mesh {
    pub fn valid(&self) -> bool {
        let n = self.vertices.len();
        (3..=300_000).contains(&n)
            && (1..=100_000).contains(&self.triangles.len())
            && self.triangles.iter().flatten().all(|&i| (i as usize) < n)
            && (self.normals.is_empty() || self.normals.len() == n)
            && (self.uv.is_empty() || self.uv.len() == n)
            && self
                .vertices
                .iter()
                .flatten()
                .chain(self.normals.iter().flatten())
                .chain(self.uv.iter().flatten())
                .all(|x| x.is_finite())
    }
}

impl Scene {
    pub fn shift_keys(&mut self, seconds: f64) {
        self.time_offset -= seconds;
        if let Some(f) = &mut self.fog {
            f.density.shift(seconds);
            f.color.shift(seconds);
            f.rays.shift(seconds);
        }
        self.camera.shift_keys(seconds);
        if let Some(f) = &mut self.focus {
            f.f_stop.shift(seconds);
            if let Some(d) = &mut f.distance {
                d.shift(seconds);
            }
        }
        if let Some(l) = &mut self.lighting {
            l.shift(seconds);
        }
        for o in &mut self.objects {
            if let Some(a) = &mut o.action {
                a.blend.shift(seconds);
            }
            if let Some(m) = &mut o.material {
                m.shift(seconds);
            }
            if let Some(d) = &mut o.deform {
                d.twist.shift(seconds);
                d.amplitude.shift(seconds);
                d.frequency.shift(seconds);
                d.phase.shift(seconds);
            }
            o.position.shift(seconds);
            o.depth.shift(seconds);
            o.tilt.shift(seconds);
            o.rotation.shift(seconds);
            o.color.shift(seconds);
            o.opacity.shift(seconds);
            o.wire.shift(seconds);
            o.wire_color.shift(seconds);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Spring {
    pub from: [f64; 3],
    #[serde(default)]
    pub delay: f64,
    pub frequency: f64,
    pub damping: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForceField {
    pub center: [f32; 3],
    pub radius: f32,
    #[serde(default)]
    pub attraction: f32,
    #[serde(default)]
    pub swirl: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum Collider {
    Floor { y: f32 },
    Sphere { center: [f32; 3], radius: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dynamics {
    #[serde(default)]
    pub fields: Vec<ForceField>,
    #[serde(default)]
    pub colliders: Vec<Collider>,
    #[serde(default)]
    pub restitution: f32,
    #[serde(default)]
    pub friction: f32,
    #[serde(default)]
    pub spring: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pin {
    Top,
    Corners,
    Left,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cloth {
    pub columns: u32,
    pub rows: u32,
    pub pin: Pin,
    pub duration: f64,
    pub gravity: [f32; 3],
    #[serde(default)]
    pub wind: [f32; 3],
    #[serde(default)]
    pub colliders: Vec<Collider>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Emitter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamics: Option<Dynamics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst: Option<u32>,
    pub seed: u32,
    pub rate: f64,
    pub life: f64,
    pub radius: f32,
    #[serde(default)]
    pub velocity: [f32; 3],
    #[serde(default)]
    pub gravity: [f32; 3],
    #[serde(default)]
    pub spread: [f32; 3],
    #[serde(default)]
    pub drag: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fog {
    pub color: Animated<Color>,
    pub density: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub rays: Animated<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    #[serde(default)]
    pub lag: f64,
    pub target: usize,
    pub limit: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub index: usize,
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub end: Option<f64>,
    #[serde(default = "normal_speed")]
    pub speed: f64,
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub blend_with: Option<usize>,
    #[serde(default = "fixed_zero")]
    pub blend: Animated<f64>,
}
fn normal_speed() -> f64 {
    1.
}
