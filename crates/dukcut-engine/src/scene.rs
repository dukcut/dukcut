//! Resolve local geometry and textures before workers start. All GLB
//! references must be internal, and a texture override wins over base color.
use anyhow::{Context, Result, ensure};
use dukcut_core::{
    Source, Timeline,
    project::{Mesh, Object3d},
    timeline::{Issue, SceneResource, Texture},
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::Cursor,
    path::Path,
    sync::Arc,
};

pub fn load(timeline: &mut Timeline, base: &Path) -> Result<(), Vec<Issue>> {
    for clip in timeline.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        match &mut clip.source {
            Source::Composition(nested) => load(&mut nested.timeline, base)?,
            Source::Scene(s) => {
                for (i, o) in s.scene.objects.iter().enumerate() {
                    let resource = read(o, base).map_err(|e| {
                        vec![Issue::new(
                            "asset_unreadable",
                            format!("{}/scene/objects/{i}", s.path),
                            format!("{e:#}"),
                        )]
                    })?;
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
    if let Some(name) = &o.glb {
        let (mesh, texture) = glb(&bytes(name)?).with_context(|| format!("load {name}"))?;
        result.mesh = Some(Arc::new(mesh));
        result.texture = texture.map(Arc::new);
    }
    if let Some(name) = &o.texture {
        result.texture = Some(Arc::new(
            png(&bytes(name)?).with_context(|| format!("decode {name}"))?,
        ));
    }
    if result.texture.is_some()
        && let Some(mesh) = result.mesh.as_deref().or(o.mesh.as_ref())
    {
        ensure!(!mesh.uv.is_empty(), "textured meshes require UVs");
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

fn glb(data: &[u8]) -> Result<(Mesh, Option<Texture>)> {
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
    ensure!(
        file.meshes().len() == 1
            && file.nodes().len() <= 1
            && file.animations().len() == 0
            && file.skins().len() == 0,
        "expected one static mesh"
    );
    for node in file.nodes() {
        ensure!(
            node.transform().matrix() == identity_transform(),
            "bake node transforms before export"
        );
    }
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
    let mesh = file.meshes().next().context("missing mesh")?;
    ensure!(mesh.primitives().len() == 1, "expected one primitive");
    let prim = mesh.primitives().next().context("missing primitive")?;
    ensure!(
        prim.mode() == gltf::mesh::Mode::Triangles && prim.morph_targets().len() == 0,
        "expected static triangles"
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
    let texture = if let Some(info) = prim
        .material()
        .pbr_metallic_roughness()
        .base_color_texture()
    {
        ensure!(info.tex_coord() == 0, "only TEXCOORD_0 is supported");
        let gltf::image::Source::View { view, .. } = info.texture().source().source() else {
            anyhow::bail!("expected embedded PNG")
        };
        Some(png(&blob[view.offset()..view.offset() + view.length()])?)
    } else {
        None
    };
    Ok((mesh, texture))
}
fn identity_transform() -> [[f32; 4]; 4] {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
