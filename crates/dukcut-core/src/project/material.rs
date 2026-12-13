//! Bounded surface programs. A node can read only earlier results, so the
//! order in the file is also the execution order.
use super::{Animated, Color, fixed_zero, is_default, white};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Lighting {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<Environment>,
    /// Directional shadow filter radius in atlas texels, 0–8.
    #[serde(default, skip_serializing_if = "is_default")]
    pub shadow_softness: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indirect: Option<Indirect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub atmosphere: Option<Atmosphere>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<PointLight>,
    pub direction: [f64; 3],
    pub color: Animated<Color>,
    pub intensity: Animated<f64>,
    pub ambient: Animated<f64>,
    pub sky: Animated<Color>,
    pub ground: Animated<Color>,
    pub shadows: bool,
    pub bloom: Animated<f64>,
    pub bloom_threshold: Animated<f64>,
    pub exposure: Animated<f64>,
    pub highlight_rolloff: Animated<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    pub path: String,
    #[serde(default = "super::fixed_one")]
    pub intensity: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub rotation: Animated<f64>,
    #[serde(default)]
    pub background: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Atmosphere {
    /// Shadow samples per atmospheric ray, 1–16. Zero selects eight.
    #[serde(default, skip_serializing_if = "is_default")]
    pub scattering_samples: u8,
    /// Single scattering strength in air, 0–4.
    #[serde(default, skip_serializing_if = "is_default")]
    pub scattering: f64,
    pub horizon: Animated<Color>,
    pub density: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub sun: Animated<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Indirect {
    /// Linear RGB tolerance for early termination of glossy rays, 0–1. Zero disables.
    #[serde(default, skip_serializing_if = "is_default")]
    pub reflection_tolerance: f64,
    /// Glossy rays per shading point, 0 or 1 keeps mirror tracing, maximum 16.
    #[serde(default, skip_serializing_if = "is_default")]
    pub reflection_samples: u8,
    #[serde(default)]
    pub spacing: f64,
    #[serde(default)]
    pub adaptive: f64,
    #[serde(default = "fixed_zero")]
    pub occlusion: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub bounce: Animated<f64>,
    #[serde(default = "fixed_zero")]
    pub reflections: Animated<f64>,
    pub radius: f64,
    #[serde(default = "default_samples")]
    pub samples: u8,
}
fn default_samples() -> u8 {
    6
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointLight {
    #[serde(default)]
    pub shadows: bool,
    pub position: Animated<[f64; 2]>,
    pub depth: Animated<f64>,
    pub color: Animated<Color>,
    pub intensity: Animated<f64>,
    pub radius: f64,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            environment: None,
            indirect: None,
            atmosphere: None,
            points: vec![],
            direction: [-0.55, -0.7, -0.65],
            color: white(),
            intensity: Animated::Fixed(1.25),
            ambient: Animated::Fixed(0.12),
            sky: Animated::Fixed(Color([160, 196, 255])),
            ground: Animated::Fixed(Color([25, 33, 52])),
            shadow_softness: 0.,
            shadows: false,
            bloom: fixed_zero(),
            bloom_threshold: Animated::Fixed(1.),
            exposure: fixed_zero(),
            highlight_rolloff: fixed_zero(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    pub transmission: Animated<f64>,
    pub ior: f64,
    pub clearcoat: Animated<f64>,
    pub clearcoat_roughness: f64,
    pub anisotropy: f64,
    pub roughness: Animated<f64>,
    pub metallic: Animated<f64>,
    pub emission: Animated<f64>,
    pub rim: Animated<f64>,
    pub rim_color: Animated<Color>,
    pub shader: Vec<ShaderNode>,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            transmission: fixed_zero(),
            ior: 1.5,
            clearcoat: fixed_zero(),
            clearcoat_roughness: 0.15,
            anisotropy: 0.,
            roughness: Animated::Fixed(0.5),
            metallic: fixed_zero(),
            emission: fixed_zero(),
            rim: fixed_zero(),
            rim_color: white(),
            shader: vec![],
        }
    }
}

pub const MAX_NODES: usize = 32;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShaderNode {
    Uv,
    Time,
    Texture,
    Fresnel,
    Value { value: Animated<f64> },
    Color { color: Animated<Color> },
    Sin { input: usize },
    Noise { input: usize },
    Add { a: usize, b: usize },
    Multiply { a: usize, b: usize },
    Mix { a: usize, b: usize, amount: usize },
}

impl ShaderNode {
    /// Check references and infer whether the output is a vector (true)
    /// or a scalar (false). Arithmetic broadcasts a scalar on all channels.
    pub fn vector(&self, previous: &[bool]) -> Result<bool, &'static str> {
        let ty = |i: usize| {
            previous
                .get(i)
                .copied()
                .ok_or("inputs must name earlier nodes, starting at zero")
        };
        match *self {
            Self::Uv | Self::Texture => Ok(true),
            Self::Time | Self::Fresnel => Ok(false),
            Self::Color { ref color } => color.problem().map_or(Ok(true), Err),
            Self::Value { ref value } => value.problem().map_or(Ok(false), Err),
            Self::Sin { input } => ty(input),
            Self::Noise { input } => {
                if ty(input)? {
                    Ok(false)
                } else {
                    Err("noise requires vector coordinates")
                }
            }
            Self::Add { a, b } | Self::Multiply { a, b } => Ok(ty(a)? | ty(b)?),
            Self::Mix { a, b, amount } => {
                let vector = ty(a)?;
                if ty(b)? != vector || ty(amount)? {
                    Err("mix requires matching inputs and a scalar amount")
                } else {
                    Ok(vector)
                }
            }
        }
    }
}

impl Lighting {
    pub(super) fn shift(&mut self, s: f64) {
        if let Some(e) = &mut self.environment {
            e.intensity.shift(s);
            e.rotation.shift(s);
        }
        if let Some(i) = &mut self.indirect {
            i.occlusion.shift(s);
            i.bounce.shift(s);
            i.reflections.shift(s);
        }
        if let Some(a) = &mut self.atmosphere {
            a.horizon.shift(s);
            a.density.shift(s);
            a.sun.shift(s);
        }
        for p in &mut self.points {
            p.position.shift(s);
            p.depth.shift(s);
            p.color.shift(s);
            p.intensity.shift(s);
        }
        self.color.shift(s);
        self.intensity.shift(s);
        self.ambient.shift(s);
        self.sky.shift(s);
        self.ground.shift(s);
        self.bloom.shift(s);
        self.bloom_threshold.shift(s);
        self.exposure.shift(s);
        self.highlight_rolloff.shift(s);
    }
}
impl Material {
    pub(super) fn shift(&mut self, s: f64) {
        self.transmission.shift(s);
        self.clearcoat.shift(s);
        self.roughness.shift(s);
        self.metallic.shift(s);
        self.emission.shift(s);
        self.rim.shift(s);
        self.rim_color.shift(s);
        for node in &mut self.shader {
            match node {
                ShaderNode::Value { value } => value.shift(s),
                ShaderNode::Color { color } => color.shift(s),
                _ => {}
            }
        }
    }
}
