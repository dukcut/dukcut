use super::{ClipAt, Issue};
use crate::project::{Geometry, Scene};

pub(in crate::timeline) fn scene_issues(scene: &Scene, at: ClipAt) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut check = |ok: bool, path: &str, message: &str| {
        if !ok {
            issues.push(at.issue("invalid_value", &format!("scene/{path}"), message));
        }
    };
    check(
        (1..=128).contains(&scene.objects.len()),
        "objects",
        "use between 1 and 128 objects",
    );
    let c = &scene.camera;
    check(
        c.near > 0.0 && c.near.is_finite(),
        "camera/near",
        "near must be positive",
    );
    check(
        c.fov.values().iter().all(|x| (1.0..=179.0).contains(x)),
        "camera/fov",
        "use 1 to 179 degrees",
    );
    for (field, problem) in [
        ("position", c.position.problem()),
        ("depth", c.depth.problem()),
        ("tilt", c.tilt.problem()),
        ("fov", c.fov.problem()),
    ] {
        if let Some(msg) = problem {
            check(false, &format!("camera/{field}"), msg);
        }
    }
    for (i, o) in scene.objects.iter().enumerate() {
        let mut field = |ok, name: &str, msg: &str| check(ok, &format!("objects/{i}/{name}"), msg);
        field(
            o.size.iter().all(|x| *x > 0. && x.is_finite()),
            "size",
            "use three positive dimensions",
        );
        field(
            (o.kind == Geometry::Mesh) == o.mesh.is_some()
                && o.mesh.as_ref().is_none_or(|m| m.valid()),
            "mesh",
            "mesh objects require valid indexed triangles, with optional per-vertex normals and UVs",
        );
        field(
            (o.kind == Geometry::Glb) == o.glb.is_some(),
            "glb",
            "only glb objects require a glb path",
        );
        field(
            o.opacity.values().iter().all(|x| (0.0..=1.0).contains(x)),
            "opacity",
            "use 0 to 1",
        );
        field(
            o.wire.values().iter().all(|x| (0.0..=1.0).contains(x)),
            "wire",
            "use 0 to 1",
        );
        for (name, problem) in [
            ("position", o.position.problem()),
            ("tilt", o.tilt.problem()),
            ("rotation", o.rotation.problem()),
            ("depth", o.depth.problem()),
            ("color", o.color.problem()),
            ("wire_color", o.wire_color.problem()),
            ("opacity", o.opacity.problem()),
            ("wire", o.wire.problem()),
        ] {
            if let Some(msg) = problem {
                field(false, name, msg);
            }
        }
    }
    issues
}
