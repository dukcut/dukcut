//! Camera motion shared by projected layers and native 3D scenes.
use super::is_default;
use super::{Animated, Camera};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraPath {
    /// Connected cubic segments in camera position/depth units.
    pub segments: Vec<[[f64; 3]; 4]>,
    pub progress: Animated<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Orbit {
    pub target: [f64; 3],
    pub radius: Animated<f64>,
    pub azimuth: Animated<f64>,
    pub elevation: Animated<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    /// Aperture blades. 0 is circular, 3–16 is polygonal.
    #[serde(default, skip_serializing_if = "is_default")]
    pub blades: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<Animated<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<usize>,
    pub f_stop: Animated<f64>,
    #[serde(default = "default_samples")]
    pub samples: u8,
}

fn default_samples() -> u8 {
    8
}

pub struct CameraPose {
    pub position: [f64; 2],
    pub depth: f64,
    pub tilt: [f64; 2],
    pub fov: f64,
    pub focal_mm: f64,
}

fn valid(a: &Animated<f64>, min: f64, max: f64) -> bool {
    a.problem().is_none() && a.values().iter().all(|x| (min..=max).contains(x))
}

impl Camera {
    pub(crate) fn motion_problem(&self) -> Option<(&'static str, &'static str)> {
        if !(1.0..=200.).contains(&self.sensor_height_mm) {
            return Some(("sensor_height_mm", "sensor height must be 1 to 200 mm"));
        }
        if self.focal_mm.as_ref().is_some_and(|a| !valid(a, 1., 2000.)) {
            return Some(("focal_mm", "use focal lengths from 1 to 2000 mm"));
        }
        if let Some(p) = &self.path {
            if self.orbit.is_some() {
                return Some(("path", "choose either a path or an orbit"));
            }
            if !(1..=256).contains(&p.segments.len())
                || p.segments
                    .iter()
                    .flatten()
                    .flatten()
                    .any(|x| !(-1e6..=1e6).contains(x))
                || p.segments.windows(2).any(|s| s[0][3] != s[1][0])
            {
                return Some((
                    "path/segments",
                    "use 1 to 256 connected cubic curves with coordinates within ±1000000",
                ));
            }
            if !valid(&p.progress, 0., 1.) {
                return Some(("path/progress", "use progress from 0 to 1"));
            }
        }
        if let Some(o) = &self.orbit
            && (!valid(&o.radius, 1e-5, 1e6)
                || !valid(&o.azimuth, -1e6, 1e6)
                || !valid(&o.elevation, -90., 90.)
                || o.target.iter().any(|x| x.abs() > 1e6 || !x.is_finite()))
        {
            return Some((
                "orbit",
                "use a positive radius, a finite target and elevation from -90 to 90 degrees",
            ));
        }
        None
    }

    pub(super) fn motion_fixed(&self) -> bool {
        self.focal_mm.as_ref().is_none_or(|v| v.fixed().is_some())
            && self
                .path
                .as_ref()
                .is_none_or(|p| p.progress.fixed().is_some())
            && self.orbit.as_ref().is_none_or(|o| {
                [&o.radius, &o.azimuth, &o.elevation]
                    .iter()
                    .all(|v| v.fixed().is_some())
            })
    }

    pub(super) fn shift_keys(&mut self, seconds: f64) {
        self.position.shift(seconds);
        self.depth.shift(seconds);
        self.tilt.shift(seconds);
        self.fov.shift(seconds);
        if let Some(v) = &mut self.focal_mm {
            v.shift(seconds);
        }
        if let Some(p) = &mut self.path {
            p.progress.shift(seconds);
        }
        if let Some(o) = &mut self.orbit {
            o.radius.shift(seconds);
            o.azimuth.shift(seconds);
            o.elevation.shift(seconds);
        }
    }

    /// The origin of the unshifted camera is one unit in front of z=0.
    pub fn sample(&self, t: f64) -> Option<CameraPose> {
        let [x, y] = self.position.at(t)?;
        let mut xyz = [x, y, self.depth.at(t)?];
        let mut tilt = self.tilt.at(t)?;
        if let Some(path) = &self.path {
            let u = path.progress.at(t)?.clamp(0., 1.) * path.segments.len() as f64;
            let i = (u as usize).min(path.segments.len().checked_sub(1)?);
            let [a, b, c, d] = path.segments[i];
            let u = u - i as f64;
            let s = 1. - u;
            for k in 0..3 {
                xyz[k] += s * s * s * a[k] + 3. * s * u * (s * b[k] + u * c[k]) + u * u * u * d[k];
            }
        } else if let Some(o) = &self.orbit {
            let yaw = o.azimuth.at(t)?;
            let pitch = o.elevation.at(t)?.clamp(-90., 90.);
            let r = o.radius.at(t)?.clamp(1e-5, 1e6);
            let (sy, cy) = yaw.to_radians().sin_cos();
            let (sp, cp) = pitch.to_radians().sin_cos();
            xyz[0] += o.target[0] - r * sy * cp;
            xyz[1] += o.target[1] + r * sp;
            xyz[2] += o.target[2] + 1. - r * cy * cp;
            tilt[0] += pitch;
            tilt[1] += yaw;
        }
        let (fov, focal_mm) = if let Some(f) = &self.focal_mm {
            let mm = f.at(t)?.clamp(1., 2000.);
            (
                2. * (self.sensor_height_mm / (2. * mm)).atan().to_degrees(),
                mm,
            )
        } else {
            let fov = self.fov.at(t)?.clamp(1., 179.);
            (
                fov,
                self.sensor_height_mm / (2. * (fov.to_radians() / 2.).tan()),
            )
        };
        Some(CameraPose {
            position: [xyz[0], xyz[1]],
            depth: xyz[2],
            tilt,
            fov,
            focal_mm,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn connected_cubics_add_to_position_and_survive_cuts() {
        let mut camera: Camera = serde_json::from_value(json!({
            "position":[1,2], "depth":0.125,
            "focal_mm":[{"t":0,"v":24},{"t":2,"v":48}],
            "path":{"progress":[{"t":0,"v":0},{"t":2,"v":1}],
            "segments":[[[0,0,0],[0,1,0],[1,1,1],[1,0,1]],
                        [[1,0,1],[2,0,1],[3,0,1],[4,0,1]]]}
        }))
        .unwrap();
        assert_eq!(camera.motion_problem(), None);
        assert!(!camera.motion_fixed());
        assert_eq!(
            camera.sample(0.).unwrap().fov,
            Camera::default().sample(0.).unwrap().fov
        );
        let half = camera.sample(0.5).unwrap();
        assert_eq!(half.position, [1.5, 2.75]);
        assert_eq!(half.depth, 0.625);
        assert_eq!(camera.sample(1.).unwrap().position, [2., 2.]);
        assert_eq!(camera.sample(2.).unwrap().position, [5., 2.]);
        camera.shift_keys(-0.5);
        let cut = camera.sample(0.).unwrap();
        assert_eq!(cut.position, half.position);
        assert_eq!(cut.focal_mm, 30.);
        camera.path.as_mut().unwrap().segments[1][0][0] = 2.;
        assert_eq!(camera.motion_problem().unwrap().0, "path/segments");
    }
}
