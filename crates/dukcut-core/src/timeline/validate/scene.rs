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
    check(
        scene.time_offset.abs() <= 1e9,
        "time_offset",
        "expected a finite offset within one billion seconds",
    );
    check(
        scene.temporal_samples == 0 || (2..=16).contains(&scene.temporal_samples),
        "temporal_samples",
        "Joint shutter and subpixel samples. 0 disables, 2–16 enables.",
    );
    check(
        (0.0..=1.).contains(&scene.temporal_tolerance)
            && (scene.temporal_tolerance == 0. || scene.temporal_samples > 0),
        "temporal_tolerance",
        "use a tolerance from 0 to 1 and enable temporal_samples for positive tolerances",
    );
    if let Some(f) = &scene.fog {
        if let Some(msg) = f.color.problem() {
            check(false, "fog/color", msg);
        }
        for (name, v) in [("density", &f.density), ("rays", &f.rays)] {
            check(
                v.problem().is_none() && v.values().iter().all(|x| (0.0..=16.).contains(x)),
                &format!("fog/{name}"),
                "use 0 to 16",
            );
        }
    }
    if let Some((field, msg)) = scene.camera.motion_problem() {
        check(false, &format!("camera/{field}"), msg);
    }
    if let Some(f) = &scene.focus {
        check(
            f.blades == 0 || (3..=16).contains(&f.blades),
            "focus/blades",
            "Aperture blades. 0 is circular, 3–16 is polygonal.",
        );
        check(
            f.distance.is_some() != f.target.is_some()
                && f.target.is_none_or(|i| i < scene.objects.len()),
            "focus",
            "choose exactly one focus distance or valid object index",
        );
        if let Some(v) = &f.distance {
            check(
                v.problem().is_none() && v.values().iter().all(|d| (0.00001..=1e6).contains(d)),
                "focus/distance",
                "use focus distances from 0.00001 to 1000000",
            );
        }
        check(
            f.f_stop.problem().is_none()
                && f.f_stop.values().iter().all(|n| (0.5..=128.).contains(n)),
            "focus/f_stop",
            "use an f-number from 0.5 to 128",
        );
        check(
            (2..=32).contains(&f.samples),
            "focus/samples",
            "use 2 to 32 lens samples",
        );
    }
    if let Some(f) = &scene.follow {
        check(
            scene.camera.orbit.is_none(),
            "follow",
            "orbit already aims at its target",
        );
        check(
            (0.0..=10.).contains(&f.lag),
            "follow/lag",
            "use 0 to 10 seconds",
        );
        check(
            f.target < scene.objects.len() && (0.0..=89.).contains(&f.limit),
            "follow",
            "use a scene object index and a turn limit from 0 to 89 degrees",
        );
    }
    if let Some(l) = &scene.lighting {
        if let Some(e) = &l.environment {
            check(
                !e.path.trim().is_empty(),
                "lighting/environment/path",
                "provide a Radiance HDR file",
            );
            for (name, v, min, max) in [
                ("intensity", &e.intensity, 0., 64.),
                ("rotation", &e.rotation, -1e6, 1e6),
            ] {
                check(
                    v.problem().is_none() && v.values().iter().all(|x| (min..=max).contains(x)),
                    &format!("lighting/environment/{name}"),
                    &format!("use a number or keyframes from {min} to {max}"),
                );
            }
        }
        check(
            (0.0..=8.).contains(&l.shadow_softness),
            "lighting/shadow_softness",
            "Directional shadow filter radius in atlas texels, 0–8.",
        );
        if let Some(i) = &l.indirect {
            check(
                (0.0..=1.).contains(&i.reflection_tolerance),
                "lighting/indirect/reflection_tolerance",
                "Linear RGB tolerance for early termination of glossy rays, 0–1. Zero disables.",
            );
            check(
                i.reflection_samples <= 16,
                "lighting/indirect/reflection_samples",
                "Glossy rays per shading point, 0 or 1 keeps mirror tracing, maximum 16.",
            );
            check(
                i.spacing == 0. || (1e-5..=1e6).contains(&i.spacing),
                "lighting/indirect/spacing",
                "use 0 or a spacing between 0.00001 and 1000000 world units",
            );
            check(
                (0.0..=1.).contains(&i.adaptive),
                "lighting/indirect/adaptive",
                "use an adaptive tolerance from 0 to 1",
            );
            check(
                (1e-5..=1e6).contains(&i.radius),
                "lighting/indirect/radius",
                "use a radius between 0.00001 and 1000000",
            );
            check(
                (1..=32).contains(&i.samples),
                "lighting/indirect/samples",
                "use 1 to 32 hemisphere samples",
            );
            for (name, v, max) in [
                ("occlusion", &i.occlusion, 1.),
                ("bounce", &i.bounce, 4.),
                ("reflections", &i.reflections, 1.),
            ] {
                check(
                    v.problem().is_none() && v.values().iter().all(|n| (0.0..=max).contains(n)),
                    &format!("lighting/indirect/{name}"),
                    &format!("use values from 0 to {max}"),
                );
            }
        }
        if let Some(a) = &l.atmosphere {
            check(
                a.scattering_samples <= 16,
                "lighting/atmosphere/scattering_samples",
                "Shadow samples per atmospheric ray, 1–16. Zero selects eight.",
            );
            check(
                (0.0..=4.).contains(&a.scattering),
                "lighting/atmosphere/scattering",
                "Single scattering strength in air, 0–4.",
            );
            check(
                scene.fog.is_none(),
                "lighting/atmosphere",
                "choose atmosphere or underwater fog",
            );
            check(
                a.horizon.problem().is_none(),
                "lighting/atmosphere/horizon",
                "expected a color or color keys",
            );
            for (name, v) in [("density", &a.density), ("sun", &a.sun)] {
                check(
                    v.problem().is_none() && v.values().iter().all(|n| (0.0..=16.).contains(n)),
                    &format!("lighting/atmosphere/{name}"),
                    "use values from 0 to 16",
                );
            }
        }
        check(
            l.points.len() <= 8,
            "lighting/points",
            "use at most 8 local lights",
        );
        for (i, p) in l.points.iter().enumerate() {
            let path = format!("lighting/points/{i}");
            check(
                (1e-5..=1e6).contains(&p.radius),
                &format!("{path}/radius"),
                "use a radius between 0.00001 and 1000000",
            );
            check(
                p.intensity.problem().is_none()
                    && p.intensity
                        .values()
                        .iter()
                        .all(|v| (0.0..=256.).contains(v)),
                &format!("{path}/intensity"),
                "use values from 0 to 256",
            );
            for (name, issue) in [
                ("color", p.color.problem()),
                ("position", p.position.problem()),
                ("depth", p.depth.problem()),
            ] {
                if let Some(msg) = issue {
                    check(false, &format!("{path}/{name}"), msg);
                }
            }
        }
        check(
            l.direction.iter().all(|n| n.is_finite() && n.abs() <= 1e6)
                && l.direction.iter().any(|n| n.abs() > 1e-6),
            "lighting/direction",
            "use a nonzero light direction",
        );
        for (name, v) in [
            ("intensity", &l.intensity),
            ("ambient", &l.ambient),
            ("bloom", &l.bloom),
            ("bloom_threshold", &l.bloom_threshold),
        ] {
            check(
                v.problem().is_none() && v.values().iter().all(|x| (0.0..=16.0).contains(x)),
                &format!("lighting/{name}"),
                "use a number or keyframes from 0 to 16",
            );
        }
        check(
            l.exposure.problem().is_none()
                && l.exposure
                    .values()
                    .iter()
                    .all(|x| (-20.0..=20.0).contains(x)),
            "lighting/exposure",
            "use a number or keyframes from -20 to 20 stops",
        );
        check(
            l.highlight_rolloff.problem().is_none()
                && l.highlight_rolloff
                    .values()
                    .iter()
                    .all(|x| (0.0..=1.0).contains(x)),
            "lighting/highlight_rolloff",
            "use a number or keyframes from 0 to 1",
        );
        for (name, v) in [("color", &l.color), ("sky", &l.sky), ("ground", &l.ground)] {
            if let Some(msg) = v.problem() {
                check(false, &format!("lighting/{name}"), msg);
            }
        }
    }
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
    let mut instance_triangles = 0usize;
    let mut instance_vertices = 0usize;
    for (i, o) in scene.objects.iter().enumerate() {
        let mut field = |ok, name: &str, msg: &str| check(ok, &format!("objects/{i}/{name}"), msg);
        field(
            (o.kind == Geometry::Particles) == o.emitter.is_some(),
            "emitter",
            "only particles require an emitter",
        );
        use crate::project::Collider;
        let bounded = |v: &[f32; 3]| v.iter().all(|x| x.abs() <= 10000.);
        let valid_colliders = |list: &[Collider]| {
            list.len() <= 8
                && list.iter().all(|c| match c {
                    Collider::Floor { y } => y.abs() <= 10000.,
                    Collider::Sphere { center, radius } => {
                        bounded(center) && *radius > 0. && *radius <= 10000.
                    }
                })
        };
        if let Some(c) = &o.cloth {
            field(
                o.kind == Geometry::Plane && o.lod.is_none() && o.instances.is_empty(),
                "cloth",
                "cloth requires a plane without instances or LOD",
            );
            field(
                (2..=48).contains(&c.columns)
                    && (2..=48).contains(&c.rows)
                    && c.duration > 0.
                    && c.duration <= 30.
                    && bounded(&c.wind)
                    && bounded(&c.gravity)
                    && valid_colliders(&c.colliders),
                "cloth",
                "use 2 to 48 cells per axis, up to 30 seconds, bounded forces and at most eight valid colliders",
            );
        }
        if o.normal_map.is_some() || o.metallic_roughness.is_some() {
            field(
                o.material.is_some(),
                "material",
                "external PBR maps require a material",
            );
        }
        if !o.instances.is_empty() || o.lod.is_some() {
            field(
                matches!(
                    o.kind,
                    Geometry::Mesh | Geometry::Plane | Geometry::Box | Geometry::Sphere
                ),
                "kind",
                "instances and LOD support meshes, spheres, boxes and planes",
            );
        }
        if !o.instances.is_empty() {
            let (mut verts, mut tris) = match o.kind {
                Geometry::Sphere => (49 * 25, 48 * 46),
                Geometry::Mesh => o
                    .mesh
                    .as_ref()
                    .map_or((0, 0), |m| (m.vertices.len(), m.triangles.len())),
                Geometry::Plane => (4, 2),
                _ => (24, 12),
            };
            if let Some(proxy) = o.lod.as_ref().and_then(|l| l.proxy.as_ref()) {
                verts = verts.max(proxy.vertices.len());
                tris = tris.max(proxy.triangles.len());
            }
            instance_triangles =
                instance_triangles.saturating_add(tris.saturating_mul(o.instances.len()));
            instance_vertices =
                instance_vertices.saturating_add(verts.saturating_mul(o.instances.len()));
            field(
                o.instances.len() <= 4096
                    && instance_triangles <= 1_000_000
                    && instance_vertices <= 2_000_000,
                "instances",
                "use up to 4096 instances per object and up to a million instanced triangles and two million instanced vertices per scene",
            );
            field(
                o.instances.iter().all(|i| {
                    i.spring.as_ref().is_none_or(|s| {
                        s.from.iter().all(|v| v.abs() <= 1e6)
                            && s.frequency > 0.
                            && s.frequency <= 120.
                            && (0.0..=1.).contains(&s.damping)
                            && s.delay.abs() <= 86400.
                    }) && i.offset.iter().all(|v| v.abs() <= 1e6)
                        && i.scale.iter().all(|v| *v > 0. && *v <= 1e6)
                        && i.yaw.abs() <= 1e6
                }),
                "instances",
                "expected bounded transforms, positive scales, spring frequency in (0,120], damping in [0,1] and delay within one day",
            );
        }
        if let Some(l) = &o.lod {
            field(
                (0.0..=1e6).contains(&l.min_pixels)
                    && (0.0..=1e6).contains(&l.simplify_below)
                    && (l.simplify_below == 0. || l.simplify_below > l.min_pixels),
                "lod",
                "use nonnegative pixel thresholds up to 1000000 with simplification above the culling threshold",
            );
            field(
                match &l.proxy {
                    Some(m) => {
                        l.simplify_below > 0.
                            && m.valid()
                            && (!m.uv.is_empty()
                                || (o.texture.is_none()
                                    && o.normal_map.is_none()
                                    && o.metallic_roughness.is_none()))
                    }
                    None => l.simplify_below == 0. || o.kind == Geometry::Sphere,
                },
                "lod/proxy",
                "simplification requires a valid proxy mesh with UVs for textures, or an automatic sphere",
            );
        }
        if let Some(v) = &o.visibility {
            field(
                v.near >= 0.
                    && v.far > v.near
                    && v.far <= 1e6
                    && (0.0..=(v.far - v.near) * 0.5).contains(&v.fade),
                "visibility",
                "use 0 <= near < far <= 1000000 and a fade up to half the interval",
            );
        }
        if let Some(e) = &o.emitter {
            field(
                e.rate > 0.
                    && e.rate <= 10000.
                    && e.life > 0.
                    && e.life <= 3600.
                    && e.burst
                        .map_or(e.rate * e.life <= 4096., |n| (1..=4096).contains(&n))
                    && e.radius > 0.
                    && e.radius <= 1.
                    && (0.0..=100.).contains(&e.drag)
                    && e.spread.iter().all(|x| (0.0..=10000.).contains(x))
                    && e.velocity
                        .iter()
                        .chain(&e.gravity)
                        .all(|v| v.abs() <= 10000.),
                "emitter",
                "expected positive rate, lifetime and radius with at most 4096 live particles",
            );
            if let Some(d) = &e.dynamics {
                let live = e.burst.map_or((e.rate * e.life).ceil(), f64::from);
                let work = live
                    * (60. * e.life).ceil()
                    * (1. + d.fields.len() as f64 + d.colliders.len() as f64);
                field(
                    work <= 2_000_000.
                        && e.life <= 30.
                        && d.fields.len() <= 8
                        && valid_colliders(&d.colliders)
                        && (0.0..=1.).contains(&d.restitution)
                        && (0.0..=1.).contains(&d.friction)
                        && (0.0..=1000.).contains(&d.spring)
                        && d.fields.iter().all(|f| {
                            bounded(&f.center)
                                && f.radius > 0.
                                && f.radius <= 10000.
                                && f.attraction.abs() <= 10000.
                                && f.swirl.abs() <= 10000.
                        }),
                    "emitter/dynamics",
                    "check force and collision ranges, up to eight of each, lifetime up to 30 seconds and two million simulation operations",
                );
            }
        }
        field(
            o.parent.is_none_or(|p| p < i),
            "parent",
            "parent must precede the child",
        );
        if let Some(d) = &o.deform {
            field(
                o.emitter.is_none(),
                "deform",
                "particle billboards do not have a deformable mesh",
            );
            for (key, v, max) in [
                ("twist", &d.twist, 3600.),
                ("amplitude", &d.amplitude, 100.),
                ("frequency", &d.frequency, 1000.),
                ("phase", &d.phase, 1e6),
            ] {
                field(
                    v.problem().is_none() && v.values().iter().all(|x| x.abs() <= max),
                    &format!("deform/{key}"),
                    &format!("use values from -{max} to {max}"),
                );
            }
        }
        if let Some(a) = &o.action {
            field(
                o.kind == Geometry::Glb
                    && a.start >= 0.
                    && a.end.is_none_or(|v| v > a.start)
                    && a.speed.abs() <= 1000.
                    && a.blend.problem().is_none()
                    && a.blend.values().iter().all(|v| (0.0..=1.).contains(v)),
                "action",
                "use a GLB animation, increasing time range, speed within ±1000 and blend from 0 to 1",
            );
        }
        if let Some(m) = &o.material {
            for (name, value, min, max) in [
                ("ior", m.ior, 1., 3.),
                ("anisotropy", m.anisotropy, -1., 1.),
                ("clearcoat_roughness", m.clearcoat_roughness, 0., 1.),
            ] {
                field(
                    (min..=max).contains(&value),
                    &format!("material/{name}"),
                    &format!("use a number from {min} to {max}"),
                );
            }
            for (name, v, max) in [
                ("transmission", &m.transmission, 1.),
                ("clearcoat", &m.clearcoat, 1.),
                ("roughness", &m.roughness, 1.),
                ("metallic", &m.metallic, 1.),
                ("emission", &m.emission, 16.),
                ("rim", &m.rim, 16.),
            ] {
                field(
                    v.problem().is_none() && v.values().iter().all(|x| (0.0..=max).contains(x)),
                    &format!("material/{name}"),
                    &format!("use a number or keyframes from 0 to {max}"),
                );
            }
            if let Some(msg) = m.rim_color.problem() {
                field(false, "material/rim_color", msg);
            }
            let mut types = Vec::new();
            field(
                m.shader.len() <= crate::project::MAX_NODES,
                "material/shader",
                "at most 32 shader nodes",
            );
            for (j, node) in m.shader.iter().take(crate::project::MAX_NODES).enumerate() {
                match node.vector(&types) {
                    Ok(vector) => types.push(vector),
                    Err(msg) => {
                        field(false, &format!("material/shader/{j}"), msg);
                        break;
                    }
                }
            }
        }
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
