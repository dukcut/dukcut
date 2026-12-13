//! Sample local TRS tracks, then propagate parents and form the joint palette.
use super::{Vec3, scalar};
use dukcut_core::{
    project::Action,
    timeline::rig::{Channel, Keys, Pose, Rig},
};
use glam::{Mat4, Quat};
fn rotation(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
    Quat::from_array(a)
        .normalize()
        .slerp(Quat::from_array(b).normalize(), k)
        .normalize()
        .to_array()
}
fn vector(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    Vec3::from(a).lerp(b.into(), k).into()
}
fn sample(nodes: &[Pose], channels: &[Channel], a: &Action, clock: f64) -> Vec<Pose> {
    let mut result = nodes.to_vec();
    let end = a.end.unwrap_or_else(|| {
        channels
            .iter()
            .map(|c| f64::from(*c.times.last().unwrap()))
            .fold(0., f64::max)
    });
    let length = end - a.start;
    let elapsed = clock * a.speed.abs();
    let elapsed = if a.repeat {
        elapsed.rem_euclid(length)
    } else {
        elapsed.clamp(0., length)
    };
    let t = if a.speed < 0. {
        end - elapsed
    } else {
        a.start + elapsed
    } as f32;
    for c in channels {
        let i = c.times.partition_point(|&s| s <= t).saturating_sub(1);
        let j = (i + 1).min(c.times.len() - 1);
        let k = if i == j || c.step {
            0.
        } else {
            ((t - c.times[i]) / (c.times[j] - c.times[i])).clamp(0., 1.)
        };
        let p = &mut result[c.node];
        match &c.values {
            Keys::Translation(v) => p.translation = vector(v[i], v[j], k),
            Keys::Scale(v) => p.scale = vector(v[i], v[j], k),
            Keys::Rotation(v) => p.rotation = rotation(v[i], v[j], k),
        }
    }
    result
}
pub(super) struct Skin<'a> {
    rig: &'a Rig,
    root: Mat4,
    palette: Vec<Mat4>,
}
impl<'a> Skin<'a> {
    pub fn new(rig: &'a Rig, action: Option<&Action>, t: f64, clock: f64) -> Self {
        let mut poses = rig.nodes.clone();
        if let Some(a) = action {
            poses = sample(&rig.nodes, &rig.animations[a.index], a, clock);
            if let Some(other) = a.blend_with {
                let k = scalar(&a.blend, t).clamp(0., 1.);
                for (p, q) in
                    poses
                        .iter_mut()
                        .zip(sample(&rig.nodes, &rig.animations[other], a, clock))
                {
                    p.scale = vector(p.scale, q.scale, k);
                    p.translation = vector(p.translation, q.translation, k);
                    p.rotation = rotation(p.rotation, q.rotation, k);
                }
            }
        }
        let mut global = vec![Mat4::IDENTITY; poses.len()];
        for &(i, parent) in &rig.order {
            let p = poses[i];
            let local = Mat4::from_scale_rotation_translation(
                p.scale.into(),
                Quat::from_array(p.rotation).normalize(),
                p.translation.into(),
            );
            global[i] = parent.map_or(local, |j| global[j] * local);
        }
        let palette = rig
            .joints
            .iter()
            .map(|(i, b)| global[*i] * Mat4::from_cols_array_2d(b))
            .collect();
        Self {
            rig,
            root: global[rig.root],
            palette,
        }
    }
    pub fn deform(&self, i: usize, p: Vec3, n: Vec3) -> (Vec3, Vec3) {
        let matrix = if self.palette.is_empty() {
            self.root
        } else {
            let (j, w) = self.rig.weights[i];
            let mut m = Mat4::ZERO;
            for k in 0..4 {
                m += self.palette[j[k] as usize] * w[k];
            }
            m
        };
        // Mesh storage has already converted the glTF Y and Z axes.
        let axes = Vec3::new(1., -1., -1.);
        let normal = if n != Vec3::ZERO && matrix.determinant().abs() > 1e-10 {
            matrix.inverse().transpose().transform_vector3(n * axes) * axes
        } else {
            Vec3::ZERO
        };
        (matrix.transform_point3(p * axes) * axes, normal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rotating_joint_stays_at_its_pivot_and_takes_the_short_arc() {
        let rest = Pose {
            translation: [0.; 3],
            rotation: Quat::IDENTITY.to_array(),
            scale: [1.; 3],
        };
        let pivot = Vec3::X * 0.3;
        let rig = Rig {
            nodes: vec![
                rest,
                Pose {
                    translation: pivot.into(),
                    ..rest
                },
            ],
            order: vec![(0, None), (1, Some(0))],
            root: 0,
            joints: vec![(1, Mat4::from_translation(-pivot).to_cols_array_2d())],
            weights: vec![([0; 4], [1., 0., 0., 0.])],
            animations: vec![vec![Channel {
                node: 1,
                times: vec![0., 1.],
                step: false,
                values: Keys::Rotation(vec![
                    rest.rotation,
                    (-Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)).to_array(),
                ]),
            }]]
            .into(),
        };
        let action = Action {
            index: 0,
            start: 0.,
            end: None,
            speed: 1.,
            repeat: false,
            blend_with: None,
            blend: dukcut_core::project::Animated::Fixed(0.),
        };
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let pose = Skin::new(&rig, Some(&action), t, t);
            let (joint, _) = pose.deform(0, pivot, Vec3::ZERO);
            assert!(joint.distance(pivot) < 1e-5);
            let (tip, _) = pose.deform(0, pivot + Vec3::X, Vec3::ZERO);
            let angle = t as f32 * std::f32::consts::FRAC_PI_2;
            assert!(tip.distance(pivot + Vec3::new(angle.cos(), -angle.sin(), 0.)) < 1e-5);
        }
    }
}
