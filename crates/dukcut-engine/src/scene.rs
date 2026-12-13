//! Resolve local geometry and textures before workers start. All GLB
//! references must be internal, and a texture override wins over base color.
mod hdr;
mod rig;
use anyhow::{Context, Result, ensure};
use dukcut_core::{
    Source, Timeline,
    project::{Animated, Material, Mesh, Object3d},
    timeline::{Issue, ScenePart, SceneResource, Texture},
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::Cursor,
    path::Path,
    sync::Arc,
};

pub fn load(timeline: &mut Timeline, base: &Path) -> Result<(), Vec<Issue>> {
    load_shared(
        timeline,
        base,
        &mut std::collections::HashMap::new(),
        &mut std::collections::HashMap::new(),
    )
}

fn load_shared(
    timeline: &mut Timeline,
    base: &Path,
    shared: &mut std::collections::HashMap<String, SceneResource>,
    skies: &mut std::collections::HashMap<String, Arc<dukcut_core::timeline::EnvironmentMap>>,
) -> Result<(), Vec<Issue>> {
    for clip in timeline.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        match &mut clip.source {
            Source::Composition(nested) => load_shared(&mut nested.timeline, base, shared, skies)?,
            Source::Scene(s) => {
                if let Some(env) = s
                    .scene
                    .lighting
                    .as_ref()
                    .and_then(|l| l.environment.as_ref())
                {
                    if !skies.contains_key(&env.path) {
                        let map = hdr::load(&base.join(&env.path)).map_err(|e| {
                            vec![Issue::new(
                                "asset_unreadable",
                                format!("{}/scene/lighting/environment/path", s.path),
                                format!("load {}: {e:#}", env.path),
                            )]
                        })?;
                        skies.insert(env.path.clone(), Arc::new(map));
                    }
                    s.environment = skies.get(&env.path).cloned();
                }
                for (i, o) in s.scene.objects.iter().enumerate() {
                    // The clip supplies its own pose and paint. Identical GLBs
                    // share decoded buffers and animation data across compositions.
                    let key = o.glb.as_ref().map(|name| {
                        format!(
                            "{:?}",
                            (
                                name,
                                &o.texture,
                                &o.normal_map,
                                &o.metallic_roughness,
                                &o.action,
                                o.material.is_some()
                            )
                        )
                    });
                    if let Some(hit) = key.as_ref().and_then(|k| shared.get(k)) {
                        s.resources.push(hit.clone());
                        continue;
                    }
                    let resource = read(o, base).map_err(|e| {
                        vec![Issue::new(
                            "asset_unreadable",
                            format!("{}/scene/objects/{i}", s.path),
                            format!("{e:#}"),
                        )]
                    })?;
                    if let Some(key) = key {
                        shared.insert(key, resource.clone());
                    }
                    s.resources.push(resource);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn read(o: &Object3d, base: &Path) -> Result<SceneResource> {
    let mut result = SceneResource::default();
    let mut hash = DefaultHasher::new();
    let mut bytes = |name: &str| -> Result<Vec<u8>> {
        let path = base.join(name);
        let data = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        result.paths.push(path);
        data.hash(&mut hash);
        Ok(data)
    };
    result.parts = if let Some(name) = &o.glb {
        glb(&bytes(name)?, o).with_context(|| format!("load {name}"))?
    } else {
        vec![ScenePart::default()]
    };
    if let Some(name) = &o.texture {
        let texture = Arc::new(png(&bytes(name)?).with_context(|| format!("decode {name}"))?);
        for part in &mut result.parts {
            part.texture = Some(texture.clone());
        }
    }
    for (name, normal) in [(&o.normal_map, true), (&o.metallic_roughness, false)] {
        if let Some(name) = name {
            let texture = Arc::new(png(&bytes(name)?).with_context(|| format!("decode {name}"))?);
            for part in &mut result.parts {
                let slot = if normal {
                    &mut part.normal_map
                } else {
                    &mut part.metallic_roughness
                };
                *slot = Some(texture.clone());
            }
        }
    }
    for part in &result.parts {
        if (part.texture.is_some()
            || part.normal_map.is_some()
            || part.metallic_roughness.is_some())
            && let Some(mesh) = part.mesh.as_deref().or(o.mesh.as_ref())
        {
            ensure!(!mesh.uv.is_empty(), "textured meshes require UVs");
        }
    }
    result.digest = hash.finish();
    Ok(result)
}

fn png(data: &[u8]) -> Result<Texture> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let (w, h) = reader.info().size();
    ensure!(
        u64::from(w) * u64::from(h) <= 16_777_216,
        "texture exceeds 16 megapixels"
    );
    let mut buf = vec![0; reader.output_buffer_size().context("PNG too large")?];
    let info = reader.next_frame(&mut buf)?;
    let rgba = buf[..info.buffer_size()]
        .chunks_exact(info.color_type.samples())
        .map(|p| match p {
            [g] => [*g, *g, *g, 255],
            [g, a] => [*g, *g, *g, *a],
            [r, g, b] => [*r, *g, *b, 255],
            [r, g, b, a] => [*r, *g, *b, *a],
            _ => unreachable!(),
        })
        .collect();
    Ok(Texture {
        width: w,
        height: h,
        rgba,
    })
}

fn glb(data: &[u8], o: &Object3d) -> Result<Vec<ScenePart>> {
    let file = gltf::Gltf::from_slice(data)?;
    ensure!(
        file.extensions_required().next().is_none(),
        "unsupported required GLB extension"
    );
    let blob = file.blob.as_deref().context("expected a binary GLB")?;
    ensure!(
        file.buffers().len() == 1
            && file.buffers().all(
                |b| matches!(b.source(), gltf::buffer::Source::Bin) && b.length() <= blob.len()
            ),
        "expected one embedded buffer"
    );
    ensure!(file.nodes().len() <= 512, "too many nodes");
    for view in file.views() {
        ensure!(
            view.offset()
                .checked_add(view.length())
                .is_some_and(|end| end <= blob.len()),
            "buffer view out of bounds"
        );
    }
    for a in file.accessors() {
        let view = a.view().context("accessor needs a buffer view")?;
        let stride = view.stride().unwrap_or(a.size());
        ensure!(
            a.sparse().is_none()
                && (1..=300_000).contains(&a.count())
                && (a.size()..=252).contains(&stride)
                && a.offset()
                    .checked_add((a.count() - 1) * stride + a.size())
                    .is_some_and(|end| end <= view.length()),
            "unsupported or out-of-bounds accessor"
        );
    }
    for image in file.images() {
        ensure!(
            matches!(
                image.source(),
                gltf::image::Source::View {
                    mime_type: "image/png",
                    ..
                }
            ),
            "only embedded PNG images are supported"
        );
    }
    let mut instances = Vec::new();
    if file.nodes().len() == 0 {
        instances.extend(file.meshes().map(|m| (None, m)));
    } else {
        let mut pending: Vec<_> = match file.default_scene().or_else(|| file.scenes().next()) {
            Some(scene) => scene.nodes().collect(),
            None => file.nodes().collect(),
        };
        let mut seen = vec![false; file.nodes().len()];
        while let Some(node) = pending.pop() {
            if std::mem::replace(&mut seen[node.index()], true) {
                continue;
            }
            pending.extend(node.children());
            if let Some(mesh) = node.mesh() {
                instances.push((Some(node.index()), mesh));
            }
        }
    }
    let mut parts: Vec<ScenePart> = Vec::new();
    let mut textures = std::collections::HashMap::new();
    let mut pixels = 16_777_216usize;
    let mut vertices = 300_000usize;
    let mut triangles = 100_000usize;
    for (root, mesh) in instances {
        for prim in mesh.primitives() {
            ensure!(parts.len() < 512, "too many primitive instances");
            let mesh = geometry(&prim, blob)?;
            vertices = vertices
                .checked_sub(mesh.vertices.len())
                .context("too many vertices")?;
            triangles = triangles
                .checked_sub(mesh.triangles.len())
                .context("too many triangles")?;
            let rig = rig::load(
                &file,
                blob,
                &prim,
                root,
                mesh.vertices.len(),
                parts.first().and_then(|p| p.rig.as_deref()),
                o.action.as_ref(),
            )?;
            let material = prim.material();
            let pbr = material.pbr_metallic_roughness();
            let mut load_map = |info: gltf::texture::Info<'_>| -> Result<Arc<Texture>> {
                ensure!(info.tex_coord() == 0, "only TEXCOORD_0 is supported");
                let image = info.texture().source();
                let gltf::image::Source::View { view, .. } = image.source() else {
                    anyhow::bail!("expected embedded PNG")
                };
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    textures.entry(image.index())
                {
                    let tex = png(&blob[view.offset()..view.offset() + view.length()])?;
                    pixels = pixels
                        .checked_sub(tex.rgba.len())
                        .context("GLB textures exceed 16 megapixels")?;
                    slot.insert(Arc::new(tex));
                }
                Ok(textures[&image.index()].clone())
            };
            let texture = pbr
                .base_color_texture()
                .filter(|_| o.texture.is_none())
                .map(&mut load_map)
                .transpose()?;
            let metallic_roughness = pbr
                .metallic_roughness_texture()
                .filter(|_| o.material.is_none())
                .map(load_map)
                .transpose()?;
            let mut tint = pbr.base_color_factor();
            if material.alpha_mode() == gltf::material::AlphaMode::Opaque {
                tint[3] = 1.;
            }
            ensure!(
                tint.iter()
                    .chain(&[pbr.metallic_factor(), pbr.roughness_factor()])
                    .all(|x| (0.0..=1.0).contains(x)),
                "invalid PBR factors"
            );
            parts.push(ScenePart {
                mesh: Some(Arc::new(mesh)),
                rig: rig.map(Arc::new),
                texture,
                tint: Some(tint),
                double_sided: material.double_sided(),
                normal_map: None,
                metallic_roughness,
                pbr: material.index().map(|_| Material {
                    metallic: Animated::Fixed(pbr.metallic_factor().into()),
                    roughness: Animated::Fixed(pbr.roughness_factor().into()),
                    ..Default::default()
                }),
            });
        }
    }
    ensure!(!parts.is_empty(), "missing mesh primitive");
    Ok(parts)
}

fn geometry(prim: &gltf::Primitive<'_>, blob: &[u8]) -> Result<Mesh> {
    ensure!(
        prim.mode() == gltf::mesh::Mode::Triangles && prim.morph_targets().len() == 0,
        "expected triangles without morph targets"
    );
    let reader = prim.reader(|_| Some(blob));
    let convert = |[x, y, z]: [f32; 3]| [x, -y, -z];
    let vertices: Vec<_> = reader
        .read_positions()
        .context("missing positions")?
        .map(convert)
        .collect();
    let indices: Vec<_> = reader.read_indices().map_or_else(
        || (0..vertices.len() as u32).collect(),
        |i| i.into_u32().collect(),
    );
    ensure!(indices.len().is_multiple_of(3), "incomplete triangle");
    let mesh = Mesh {
        vertices,
        triangles: indices.as_chunks::<3>().0.to_vec(),
        normals: reader
            .read_normals()
            .map(|n| n.map(convert).collect())
            .unwrap_or_default(),
        uv: reader
            .read_tex_coords(0)
            .map(|u| u.into_f32().collect())
            .unwrap_or_default(),
    };
    ensure!(
        mesh.valid(),
        "invalid triangle indices or vertex attributes"
    );
    Ok(mesh)
}
fn identity_transform() -> [[f32; 4]; 4] {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
