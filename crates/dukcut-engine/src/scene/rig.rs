//! Check the hierarchy and animation streams before sharing them with workers.
use super::identity_transform;
use anyhow::{Context, Result, bail, ensure};
use dukcut_core::{
    project::Action,
    timeline::rig::{Channel, Keys, Pose, Rig},
};
use gltf::{
    Semantic,
    accessor::{DataType, Dimensions},
    animation::{Interpolation, Property, util::ReadOutputs},
};

fn quaternion(q: [f32; 4]) -> bool {
    (q.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 0.01
}

pub(super) fn load(
    file: &gltf::Gltf,
    blob: &[u8],
    prim: &gltf::Primitive<'_>,
    root: Option<usize>,
    count: usize,
    previous: Option<&Rig>,
    action: Option<&Action>,
) -> Result<Option<Rig>> {
    let n = file.nodes().len();
    if n == 0 {
        ensure!(
            action.is_none() && file.animations().len() == 0 && file.skins().len() == 0,
            "animation requires nodes"
        );
        return Ok(None);
    }
    ensure!(
        n <= 512 && file.skins().len() <= 1 && file.animations().len() <= 64,
        "too many nodes, skins or actions"
    );

    let mut parents = vec![None; n];
    let mut nodes = Vec::new();
    for node in file.nodes() {
        for child in node.children() {
            ensure!(
                parents[child.index()].replace(node.index()).is_none(),
                "multiple parents"
            );
        }
        let (translation, rotation, scale) = node.transform().decomposed();
        ensure!(
            quaternion(rotation) && translation.iter().chain(&scale).all(|x| x.is_finite()),
            "invalid node transform"
        );
        nodes.push(Pose {
            translation,
            rotation,
            scale,
        });
    }
    let root = root.context("expected a mesh node")?;
    let mut order: Vec<_> = parents
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.is_none().then_some((i, None)))
        .collect();
    let mut cursor = 0;
    while cursor < order.len() {
        let parent = order[cursor].0;
        order.extend(
            parents
                .iter()
                .enumerate()
                .filter_map(|(i, p)| (*p == Some(parent)).then_some((i, *p))),
        );
        cursor += 1;
    }
    ensure!(order.len() == n, "cyclic node hierarchy");
    let mut rig = Rig {
        root,
        nodes,
        order,
        joints: vec![],
        weights: vec![],
        animations: Default::default(),
    };
    if let Some(skin) = file.nodes().nth(root).unwrap().skin() {
        let len = skin.joints().len();
        ensure!((1..=256).contains(&len), "use 1 to 256 joints");
        ensure!(
            skin.inverse_bind_matrices()
                .is_none_or(|a| a.dimensions() == Dimensions::Mat4
                    && a.data_type() == DataType::F32
                    && a.count() == len),
            "expected one MAT4 per inverse bind"
        );
        let matrices: Vec<_> = match skin.reader(|_| Some(blob)).read_inverse_bind_matrices() {
            Some(m) => m.collect(),
            None => vec![identity_transform(); len],
        };
        ensure!(
            matrices.len() == len && matrices.iter().flatten().flatten().all(|x| x.is_finite()),
            "invalid inverse binds"
        );
        rig.joints = skin
            .joints()
            .map(|node| node.index())
            .zip(matrices)
            .collect();
        for (semantic, attribute) in prim.attributes() {
            let valid = match semantic {
                Semantic::Joints(set) => {
                    set == 0
                        && attribute.dimensions() == Dimensions::Vec4
                        && matches!(attribute.data_type(), DataType::U8 | DataType::U16)
                }
                Semantic::Weights(set) => {
                    set == 0
                        && attribute.dimensions() == Dimensions::Vec4
                        && matches!(
                            attribute.data_type(),
                            DataType::F32 | DataType::U8 | DataType::U16
                        )
                }
                _ => true,
            };
            ensure!(
                valid,
                "expected JOINTS_0 and WEIGHTS_0 with four components"
            );
        }
        let reader = prim.reader(|_| Some(blob));
        let indices = reader
            .read_joints(0)
            .context("missing JOINTS_0")?
            .into_u16();
        let weights = reader
            .read_weights(0)
            .context("missing WEIGHTS_0")?
            .into_f32();
        ensure!(
            indices.len() == count && weights.len() == count,
            "expected four weights per vertex"
        );
        for (ids, w) in indices.zip(weights) {
            let sum = w.iter().sum::<f32>();
            ensure!(
                ids.iter().all(|&i| usize::from(i) < len)
                    && w.iter().all(|&x| x >= 0.)
                    && sum.is_finite()
                    && sum > 0.,
                "invalid skin influences"
            );
            rig.weights.push((ids, w.map(|x| x / sum)));
        }
    }
    if let Some(previous) = previous {
        rig.animations = previous.animations.clone();
        return Ok(Some(rig));
    }
    let mut animations = vec![];
    let mut budget = 1_000_000usize;
    for anim in file.animations() {
        let mut channels = vec![];
        for channel in anim.channels() {
            let sampler = channel.sampler();
            let step = match sampler.interpolation() {
                Interpolation::Step => true,
                Interpolation::Linear => false,
                _ => bail!("use STEP or LINEAR animation"),
            };
            let output = sampler.output();
            let valid = match channel.target().property() {
                Property::Translation | Property::Scale => {
                    output.dimensions() == Dimensions::Vec3 && output.data_type() == DataType::F32
                }
                Property::Rotation => {
                    output.dimensions() == Dimensions::Vec4 && output.data_type() != DataType::U32
                }
                Property::MorphTargetWeights => false,
            };
            ensure!(valid, "expected translation, rotation or scale values");
            let len = sampler.input().count();
            budget = budget.checked_sub(len).context("too many animation keys")?;
            ensure!(
                sampler.output().count() == len
                    && sampler.input().dimensions() == Dimensions::Scalar
                    && sampler.input().data_type() == DataType::F32,
                "invalid animation counts or times"
            );
            let reader = channel.reader(|_| Some(blob));
            let times: Vec<_> = reader.read_inputs().context("missing key times")?.collect();
            ensure!(
                times.len() == len
                    && times.iter().all(|t| t.is_finite() && *t >= 0.)
                    && times.windows(2).all(|p| p[0] < p[1]),
                "invalid key times"
            );
            let values = match reader.read_outputs().context("missing animation values")? {
                ReadOutputs::Rotations(r) => Keys::Rotation(r.into_f32().collect()),
                ReadOutputs::Translations(v) => Keys::Translation(v.collect()),
                ReadOutputs::Scales(v) => Keys::Scale(v.collect()),
                _ => bail!("morph targets unsupported"),
            };
            ensure!(
                match &values {
                    Keys::Rotation(v) => v.len() == len && v.iter().copied().all(quaternion),
                    Keys::Translation(v) | Keys::Scale(v) =>
                        v.len() == len && v.iter().flatten().all(|x| x.is_finite()),
                },
                "invalid animation values"
            );
            channels.push(Channel {
                node: channel.target().node().index(),
                times,
                step,
                values,
            });
        }
        animations.push(channels);
    }
    rig.animations = animations.into();
    if let Some(a) = action {
        for index in [Some(a.index), a.blend_with].into_iter().flatten() {
            let channels = rig
                .animations
                .get(index)
                .context("unknown animation index")?;
            let duration = channels
                .iter()
                .map(|c| f64::from(*c.times.last().unwrap()))
                .fold(0., f64::max);
            ensure!(
                a.start < duration && a.end.is_none_or(|e| e <= duration + 1e-6),
                "animation range outside action"
            );
        }
    }
    Ok(Some(rig))
}
