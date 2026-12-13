use crate::common::{options, picture::colour_at, project::write_with_compositions, workspace};
use dukcut_engine::{RenderOptions, load, render};
use serde_json::{Value, json};
use std::path::Path;

fn track(objects: Vec<Value>) -> String {
    json!({"id":"v","kind":"video","clips":[{"id":"world","scene":{"objects":objects},"start":0,"duration":0.2}]}).to_string()
}

#[test]
fn intersecting_meshes_use_depth_and_transparent_layers_use_distance() {
    let dir = workspace("scene_depth");
    let triangle = |z: f64, color: &str| {
        json!({"kind":"mesh","color":color,"mesh":{
        "vertices":[[-0.5,0.3,z],[0.5,0.3,-z],[0.,-0.4,0.]],"triangles":[[0,1,2]]}})
    };
    let red = triangle(0.3, "#ff0000");
    let blue = triangle(-0.3, "#0000ff");
    let glass =
        json!({"kind":"plane","size":[0.6,0.6,1],"depth":-0.4,"opacity":0.5,"color":"#00ff00"});
    let mut objects = vec![red, blue, glass];
    for _ in 0..2 {
        let timeline = load(&write_with_compositions(&dir, "", &track(objects.clone()))).unwrap();
        let [r, g, b] = colour_at(&timeline, 0, 130, 90);
        assert!(g > 110 && b > 110 && r < 10, "{r} {g} {b}");
        let [r, g, b] = colour_at(&timeline, 0, 190, 90);
        assert!(g > 110 && r > 110 && b < 10, "{r} {g} {b}");
        objects.reverse();
    }
}

fn write_png(path: &Path, rgb: [u8; 3]) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgb)
        .unwrap();
}

#[test]
fn texture_contents_invalidate_nested_pieces_and_diff() {
    let dir = workspace("scene_texture");
    let scene = track(vec![
        json!({"kind":"sphere","texture":"map.png","size":[0.6,0.6,0.6]}),
    ]);
    let path = write_with_compositions(
        &dir,
        &format!(r#""ball":{{"tracks":[{scene}]}}"#),
        r#"{"id":"main","kind":"video","clips":[{"id":"show","composition":"ball","start":0,"duration":0.2}]}"#,
    );
    let opts = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let output = dir.join("scene.mp4");
    let texture = dir.join("map.png");
    write_png(&texture, [255, 0, 0]);
    let before = load(&path).unwrap();
    assert_eq!(render(&before, &output, &opts).unwrap().cached, 0);
    assert_eq!(render(&before, &output, &opts).unwrap().cached, 6);
    write_png(&texture, [0, 0, 255]);
    let after = load(&path).unwrap();
    assert_eq!(render(&after, &output, &opts).unwrap().cached, 0);
    assert_eq!(dukcut_core::diff::changed_frames(&before, &after), [0..6]);
    assert!(colour_at(&before, 0, 160, 90)[0] > 245 && colour_at(&after, 0, 160, 90)[2] > 245);
}

#[test]
fn embedded_glb_is_loaded_and_required_extensions_are_rejected() {
    let dir = workspace("scene_glb");
    let path = write_with_compositions(
        &dir,
        "",
        &track(vec![json!({"kind":"glb","glb":"model.glb"})]),
    );
    let mut doc = json!({"asset":{"version":"2.0"},"buffers":[{"byteLength":36}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-0.4,-0.4,0],"max":[0.4,0.4,0]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]});
    let write = |doc: &Value| {
        let mut json = doc.to_string().into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bytes = Vec::new();
        for v in [
            0x46546c67,
            2,
            json.len() as u32 + 64,
            json.len() as u32,
            0x4e4f534a,
        ] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(json);
        bytes.extend(36u32.to_le_bytes());
        bytes.extend(0x004e4942u32.to_le_bytes());
        for f in [-0.4f32, -0.4, 0., 0.4, -0.4, 0., 0., 0.4, 0.] {
            bytes.extend(f.to_le_bytes());
        }
        std::fs::write(dir.join("model.glb"), bytes).unwrap();
    };
    write(&doc);
    assert!(colour_at(&load(&path).unwrap(), 0, 160, 90)[0] > 245);
    doc["materials"] = json!([
        {"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1],"metallicFactor":0}},
        {"pbrMetallicRoughness":{"baseColorFactor":[0,1,0,1],"metallicFactor":0}}
    ]);
    doc["meshes"] = json!([
        {"primitives":[{"attributes":{"POSITION":0},"material":0},{"attributes":{"POSITION":0},"material":0}]},
        {"primitives":[{"attributes":{"POSITION":0},"material":1}]}
    ]);
    doc["nodes"] = json!([{"children":[1,2],"translation":[0.1,0,0]},
        {"mesh":0,"translation":[-0.45,0,0]}, {"mesh":1,"translation":[0.25,0,0]}, {"mesh":0}]);
    doc["scenes"] = json!([{"nodes":[3]},{"nodes":[0]}]);
    doc["scene"] = json!(1);
    write(&doc);
    let tl = load(&path).unwrap();
    let [r, g, _] = colour_at(&tl, 0, 105, 90);
    assert!(r > g + 50, "{r} {g}");
    let [r, g, _] = colour_at(&tl, 0, 215, 90);
    assert!(g > r + 50, "{r} {g}");
    assert!(colour_at(&tl, 0, 160, 90)[0] < 10);
    doc["nodes"][1]["children"] = json!([0]);
    write(&doc);
    assert!(load(&path).is_err());
    doc["nodes"][1].as_object_mut().unwrap().remove("children");
    doc["extensionsRequired"] = json!(["unknown"]);
    write(&doc);
    assert_eq!(load(&path).unwrap_err()[0].code, "asset_unreadable");
}

#[test]
fn invalid_programs_fail_before_rendering() {
    let dir = workspace("scene_invalid_shader");
    for shader in [
        json!([{"op":"sin","input":0}]),
        json!([{"op":"time"},{"op":"noise","input":0}]),
        json!([{"op":"uv"},{"op":"mix","a":0,"b":0,"amount":0}]),
        json!(vec![json!({"op":"time"}); 33]),
    ] {
        let objects = vec![json!({"kind":"box","material":{"shader":shader}})];
        let path = write_with_compositions(&dir, "", &track(objects));
        let issues = load(&path).unwrap_err();
        assert!(
            issues[0]
                .path
                .starts_with("/tracks/0/clips/0/scene/objects/0/material/shader")
        );
    }
}

#[test]
fn a_shader_uses_clip_time_and_linear_emission_blooms_outside_geometry() {
    let dir = workspace("scene_emission");
    let mut clip:Value=serde_json::from_str(&track(vec![json!({
        "kind":"plane","size":[0.2,0.2,1.0],
        "material":{"emission":8,"shader":[{"op":"time"},{"op":"value","value":5},{"op":"multiply","a":0,"b":1}]}
    })])).unwrap();
    clip["clips"][0]["scene"]["lighting"] =
        json!({"bloom":1.,"intensity":0.,"ambient":0.,"sky":"#000000","ground":"#000000"});
    let timeline = load(&write_with_compositions(&dir, "", &clip.to_string())).unwrap();
    assert!(colour_at(&timeline, 0, 160, 90)[0] < 3);
    assert!(colour_at(&timeline, 4, 160, 90)[0] > 248);
    assert!(colour_at(&timeline, 4, 181, 90)[0] > 60);
    assert!(colour_at(&timeline, 4, 210, 90)[0] < 3);
}

#[test]
fn a_box_casts_a_directional_shadow_on_another_surface() {
    let dir = workspace("scene_shadow");
    let clip: Value = serde_json::from_str(&track(vec![
        json!({"kind":"plane","size":[1.5,1.,1.],"depth":0.3,"material":{}}),
        json!({"kind":"box","size":[0.15,0.15,0.15]}),
    ]))
    .unwrap();
    let pixel = |shadows: bool| {
        let mut scene = clip["clips"][0]["scene"].clone();
        scene["lighting"] = json!({"direction":[-1.,0.,-1.],"shadows":shadows,"ambient":0.01});
        let track = json!({"id":"s","kind":"video","clips":[{"id":"c","scene":scene,"start":0,"duration":1}]});
        let timeline = load(&write_with_compositions(&dir, "", &track.to_string())).unwrap();
        colour_at(&timeline, 0, 201, 90)[0]
    };
    assert!(pixel(true) + 100 < pixel(false));
}

#[test]
fn diving_is_seekable_and_piece_boundaries_do_not_depend_on_workers() {
    use dukcut_engine::stills;
    use dukcut_media::VideoReader;
    let dir = workspace("scene_dive");
    let path = dir.join("dive.json");
    let project = |seed: u32, offset: f64, rate: f64| {
        let data = json!({"version":1,"output":{"width":96,"height":54,"fps":4},
        "tracks":[{"kind":"video","id":"v","clips":[{"id":"sea","start":0,"duration":9,
        "scene":{"time_offset":offset,"fog":{"color":"#125577","density":0.35,"rays":0.4},
        "objects":[{"kind":"water","position":[0,-0.25],"size":[4,1,4],"double_sided":true,"material":{}},
        {"kind":"particles","size":[2,1,1],"emitter":{"seed":seed,"life":3,"rate":rate,"radius":0.045,"velocity":[0,-0.06,0],"drag":0.8,"spread":[0.15,0.1,0.03]}}]}}]}]});
        std::fs::write(&path, data.to_string()).unwrap();
        load(&path)
    };
    let tl = project(1, 0., 60.).unwrap();
    let at = |tl: &dukcut_core::Timeline, n| stills::frame(tl, n, None).unwrap().pixels;
    let direct = at(&tl, 32);
    assert!(direct != at(&project(2, 0., 60.).unwrap(), 32));
    assert!(direct == at(&project(1, 8., 60.).unwrap(), 0));
    assert!(project(1, 0., 2000.).is_err());
    let encode = |workers, frames: std::ops::Range<i64>| {
        let count = frames.end - frames.start;
        let output = dir.join("sea.mp4");
        render(
            &tl,
            &output,
            &RenderOptions {
                workers: Some(workers),
                frames: Some(frames),
                encode: options(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut reader = VideoReader::open(&output).unwrap();
        let mut pictures = Vec::new();
        for i in 0..count {
            let p = reader.frame_at(tl.fps.frame_time(i)).unwrap();
            pictures.push(
                p.data(0)
                    .chunks(p.stride(0))
                    .take(54)
                    .flat_map(|row| row[..96].iter().copied())
                    .collect::<Vec<_>>(),
            );
        }
        pictures
    };
    let sequential = encode(1, 0..36);
    assert!(sequential == encode(2, 0..36));
    assert!(sequential[32..] == encode(3, 32..36));
}

#[test]
fn skinned_glb_samples_actions_in_both_directions_and_blends_local_poses() {
    let dir = workspace("skinned_glb");
    let mut data = Vec::new();
    for f in [-0.08f32, -0.08, 0., 0.08, -0.08, 0., 0., 0.08, 0.] {
        data.extend(f.to_le_bytes());
    }
    data.extend([1, 0, 0, 0].repeat(3));
    for f in [0.75f32, 0.25, 0., 0.].repeat(3) {
        data.extend(f.to_le_bytes());
    }
    for f in [0f32, 1., 0., 0., 0., 0.4, 0., 0., 0., 0., 0., -0.4, 0., 0.] {
        data.extend(f.to_le_bytes());
    }
    let animation = |output| json!({"samplers":[{"input":3,"output":output}],"channels":[{"sampler":0,"target":{"node":2,"path":"translation"}}]});
    let doc = json!({"asset":{"version":"2.0"},"buffers":[{"byteLength":data.len()}],
        "bufferViews":[{"buffer":0,"byteLength":data.len()}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-0.08,-0.08,0],"max":[0.08,0.08,0]},
        {"bufferView":0,"byteOffset":36,"componentType":5121,"count":3,"type":"VEC4"},
        {"bufferView":0,"byteOffset":48,"componentType":5126,"count":3,"type":"VEC4"},
        {"bufferView":0,"byteOffset":96,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]},
        {"bufferView":0,"byteOffset":104,"componentType":5126,"count":2,"type":"VEC3"},
        {"bufferView":0,"byteOffset":128,"componentType":5126,"count":2,"type":"VEC3"}],
        "nodes":[{"mesh":0,"skin":0},{"children":[2]},{}],"skins":[{"joints":[1,2]}],
        "animations":[animation(4),animation(5)],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}]});
    let mut header = doc.to_string().into_bytes();
    header.resize(header.len().next_multiple_of(4), b' ');
    let mut bytes = Vec::new();
    for v in [
        0x46546c67,
        2,
        (header.len() + data.len() + 28) as u32,
        header.len() as u32,
        0x4e4f534a,
    ] {
        bytes.extend(v.to_le_bytes());
    }
    bytes.extend(header);
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(0x004e4942u32.to_le_bytes());
    bytes.extend(data);
    std::fs::write(dir.join("rig.glb"), bytes).unwrap();
    let model = |action: Value, offset: f64| {
        let track = json!({"id":"v","kind":"video","clips":[{"id":"c","start":0,"duration":2,
        "scene":{"time_offset":offset,"objects":[{"kind":"glb","glb":"rig.glb","action":action}]}}]});
        load(&write_with_compositions(&dir, "", &track.to_string()))
    };
    let forward = model(json!({"index":0}), 0.).unwrap();
    let frame = |a, t| {
        dukcut_engine::stills::frame(&model(a, t).unwrap(), 0, None)
            .unwrap()
            .pixels
    };
    let reference = dukcut_engine::stills::frame(&forward, 10, None).unwrap();
    assert!(reference.pixel(178, 90)[0] > 240 && reference.pixel(160, 90)[0] < 10);
    assert!(reference.pixels == frame(json!({"index":0,"speed":-1}), 2. / 3.));
    assert!(reference.pixels == frame(json!({"index":0,"start":0.25,"end":0.75}), 1. / 12.));
    assert!(reference.pixels == frame(json!({"index":0,"repeat":true}), 4. / 3.));
    assert!(
        frame(json!({"index":0,"blend_with":1,"blend":0.5}), 0.5) == frame(json!({"index":0}), 0.)
    );
    assert!(model(json!({"index":2}), 0.).is_err());
    assert!(model(json!({"index":0,"end":2}), 0.).is_err());
}

#[test]
fn child_pivots_camera_limits_and_scene_exposure() {
    let dir = workspace("scene_parent");
    let scene = |parent, limit, shutter| {
        let tr = json!({"id":"v","kind":"video","clips":[{"id":"c","start":0,"duration":0.3,
            "motion_blur":{"shutter":shutter},"scene":{"follow":{"target":1,"limit":limit},
            "objects":[{"kind":"box","opacity":0,"rotation":[{"t":0,"v":0},{"t":0.2,"v":180}]},
            {"kind":"sphere","size":[0.06,0.06,0.06],"position":[0.3,0],"parent":parent}]}}]});
        load(&write_with_compositions(&dir, "", &tr.to_string()))
    };
    let tracked = scene(0, 40, 0).unwrap();
    for n in 0..7 {
        assert!(colour_at(&tracked, n, 160, 90)[0] > 220);
    }
    let fixed = scene(0, 0, 0).unwrap();
    assert!(colour_at(&fixed, 0, 214, 90)[0] > 220);
    assert!(colour_at(&fixed, 3, 160, 144)[0] > 220);
    assert!(colour_at(&fixed, 6, 106, 90)[0] > 220);
    let blurred = scene(0, 0, 1).unwrap();
    assert!(colour_at(&blurred, 3, 160, 144)[0] < 210);
    let opts = RenderOptions {
        cache: Some(dir.join("cache")),
        encode: options(),
        ..Default::default()
    };
    let output = dir.join("wheel.mp4");
    render(&fixed, &output, &opts).unwrap();
    assert_eq!(render(&blurred, &output, &opts).unwrap().cached, 0);
    assert!(scene(1, 45, 0).is_err());
    assert!(scene(0, 95, 0).is_err());
}

#[test]
fn scene_layers_survive_overlays_and_recover_from_damage() {
    let dir = workspace("scene_layers");
    let opts = RenderOptions {
        encode: options(),
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let draw = |color: &str, depth: f64, options: &RenderOptions| {
        let scene = track(vec![
            json!({"kind":"sphere","depth":depth,"size":[0.55,0.55,0.55],
            "material":{},"position":[{"t":0,"v":[0,0]},{"t":0.2,"v":[0.1,0]}]}),
        ]);
        let overlay = json!({"id":"overlay","kind":"video","clips":[{"id":"badge","start":0,"duration":0.2,
            "shape":{"size":[0.15,0.1],"color":color}}]});
        let path = write_with_compositions(&dir, "", &format!("{scene},{overlay}"));
        render(&load(&path).unwrap(), &dir.join("out.mp4"), options).unwrap()
    };
    assert_eq!(draw("#ffffff", 0., &opts).scene_cache_hits, 0);
    let changed = draw("#ff0000", 0., &opts);
    assert_eq!(changed.cached, 0);
    assert_eq!(changed.scene_cache_hits, 6);
    let layer = std::fs::read_dir(opts.cache.as_ref().unwrap())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "layer"))
        .unwrap();
    std::fs::write(layer, b"damaged").unwrap();
    assert_eq!(draw("#00ff00", 0., &opts).scene_cache_hits, 5);
    assert_eq!(draw("#0000ff", 0., &opts).scene_cache_hits, 6);
    assert_eq!(draw("#0000ff", 0.1, &opts).scene_cache_hits, 0);
    assert_eq!(
        draw(
            "#0000ff",
            0.,
            &RenderOptions {
                cache: None,
                ..opts
            }
        )
        .scene_cache_hits,
        0
    );
}

#[test]
fn exposure_uses_linear_stops_before_bloom_and_rolloff() {
    let dir = workspace("scene_exposure");
    let sample = |lighting: Value| {
        let mut clip: Value = serde_json::from_str(&track(vec![
            json!({"kind":"plane","color":"#808080","size":[0.2,0.2,1]}),
        ]))
        .unwrap();
        clip["clips"][0]["scene"]["lighting"] = lighting;
        load(&write_with_compositions(&dir, "", &clip.to_string()))
    };
    let tl = sample(json!({"exposure":[{"t":0,"v":0},{"t":0.1,"v":1}]})).unwrap();
    assert!((125..=131).contains(&colour_at(&tl, 0, 160, 90)[0]));
    assert!((173..=179).contains(&colour_at(&tl, 3, 160, 90)[0]));
    let bright = sample(json!({"bloom":2,"bloom_threshold":0.05})).unwrap();
    assert!(colour_at(&bright, 0, 179, 90)[0] > 20);
    assert!(sample(json!({"exposure":21})).is_err());
    assert!(sample(json!({"highlight_rolloff":1.5})).is_err());
    assert!(sample(json!({"bloom_threshold":-1})).is_err());
}

#[test]
fn camera_focus_tracking_and_orbit() {
    let dir = workspace("lens");
    let mut scene = json!({"objects":[{"kind":"plane","color":"#ffffff","size":[0.2,0.2,1]}],"camera":{"focal_mm":48},"focus":{"target":0,"f_stop":0.5}});
    let read = |scene: &Value| {
        load(&write_with_compositions(&dir,"",&json!({"id":"v","kind":"video","clips":[{"id":"lens","scene":scene,"start":0,"duration":1}]}).to_string()))
    };
    let sharp = read(&scene).unwrap();
    assert!(colour_at(&sharp, 0, 193, 90)[0] > 240);
    assert!(colour_at(&sharp, 0, 199, 90)[0] < 10);
    scene["focus"] = json!({"distance":[{"t":0,"v":0.5},{"t":0.5,"v":1}],"f_stop":0.5});
    let rack = read(&scene).unwrap();
    assert!(colour_at(&rack, 0, 199, 90)[0] > 30);
    assert_eq!(colour_at(&rack, 15, 199, 90), colour_at(&sharp, 0, 199, 90));
    scene["focus"] = Value::Null;
    scene["objects"][0] = json!({"kind":"sphere","size":[0.08,0.08,0.08],"color":"#ffffff","position":[{"t":0,"v":[0,0]},{"t":0.5,"v":[0.4,0]}]});
    scene["camera"] = json!({"orbit":{"target":[0.4,0,0],"radius":1,"azimuth":122,"elevation":30}});
    assert!(colour_at(&read(&scene).unwrap(), 15, 160, 90)[0] > 200);
    scene["camera"] = json!({});
    scene["follow"] = json!({"target":0,"limit":60,"lag":0.3});
    let delayed = read(&scene).unwrap();
    let before = colour_at(&delayed, 15, 160, 90);
    assert!(before[0] < 10);
    assert!(colour_at(&delayed, 0, 160, 90)[0] > 200);
    assert_eq!(before, colour_at(&delayed, 15, 160, 90));
    scene["follow"]["lag"] = json!(0);
    assert!(colour_at(&read(&scene).unwrap(), 15, 160, 90)[0] > 200);
    for bad in [
        json!({"focal_mm":0}),
        json!({"path":{"segments":[],"progress":0}}),
    ] {
        scene["camera"] = bad;
        assert!(read(&scene).is_err());
    }
}

#[test]
fn distance_ranges_use_world_space_and_fade_at_the_far_edge() {
    let dir = workspace("distance");
    let sample = |depth: f64, fade: f64| {
        let input = track(vec![
            json!({"kind":"plane","opacity":0,"depth":depth}),
            json!({"kind":"plane","parent":0,"color":"#ffffff","visibility":{"near":0,"far":2,"fade":fade}}),
        ]);
        load(&write_with_compositions(&dir, "", &input))
            .map(|timeline| colour_at(&timeline, 0, 160, 90)[0])
    };
    assert!(sample(0., 1.).unwrap() > 240);
    assert!((100..155).contains(&sample(0.5, 1.).unwrap()));
    assert!(sample(1., 1.).unwrap() < 10);
    assert!(sample(0., 1.1).is_err());
}

#[test]
fn local_lights_and_sky_respond_to_distance_and_view() {
    let dir = workspace("atmosphere");
    let mut scene = json!({
        "objects":[{"kind":"plane","size":[0.4,0.4,1],"material":{"roughness":1}}],
        "lighting":{"intensity":0,"ambient":0,"ground":"#000000","sky":"#000000",
            "points":[{"position":[0,0],"depth":[{"t":0,"v":-0.1},{"t":0.1,"v":-1}],"radius":0.5,"color":"#ff0000","intensity":2}]}
    });
    let read = |scene: &Value| {
        let input = json!({"id":"v","kind":"video","clips":[{"id":"lit","start":0,"duration":1,"scene":scene}]});
        load(&write_with_compositions(&dir, "", &input.to_string()))
    };
    let lamp = read(&scene).unwrap();
    let [r, g, b] = colour_at(&lamp, 0, 160, 90);
    assert!(r > 230 && g < 15 && b < 15);
    assert!(colour_at(&lamp, 4, 160, 90)[0] < 10);
    scene["lighting"]["points"][0]["radius"] = json!(0);
    assert!(read(&scene).is_err());
    scene["lighting"]["points"] = json!([]);
    scene["lighting"]["sky"] = json!("#0000ff");
    scene["lighting"]["atmosphere"] = json!({"horizon":"#ff0000","density":4});
    let sky = read(&scene).unwrap();
    assert!(colour_at(&sky, 0, 160, 90)[0] > 230);
    assert!(colour_at(&sky, 0, 160, 8)[2] > 200);
    scene["camera"] = json!({"tilt":[-60,0]});
    assert!(colour_at(&read(&scene).unwrap(), 0, 160, 8)[2] < 15);
    scene["fog"] = json!({"color":"#ffffff","density":0.1});
    assert!(read(&scene).is_err());
}

#[test]
fn instances_use_local_transforms_and_select_detail_independently() {
    let dir = workspace("instances");
    let sample = |object: Value| load(&write_with_compositions(&dir, "", &track(vec![object])));
    let mut object = json!({"kind":"plane","size":[0.2,0.2,1],"color":"#ffffff",
        "instances":[{"offset":[-0.25,0,0]},{"offset":[0.5,0,1]}],
        "lod":{"min_pixels":0,"simplify_below":27,"proxy":{
            "vertices":[[-0.5,0.5,0],[0.5,0.5,0],[0,0,0]],"triangles":[[0,1,2]]}}});
    let timeline = sample(object.clone()).unwrap();
    assert!(colour_at(&timeline, 0, 115, 85)[0] > 240);
    assert!(colour_at(&timeline, 0, 160, 90)[0] < 10);
    assert!(colour_at(&timeline, 0, 205, 85)[0] < 10);
    assert!(colour_at(&timeline, 0, 205, 95)[0] > 240);
    object["lod"] = json!({"min_pixels":27});
    assert!(colour_at(&sample(object.clone()).unwrap(), 0, 205, 95)[0] < 10);
    object["instances"][0]["scale"] = json!([0, 1, 1]);
    assert!(sample(object).is_err());
    assert!(
        sample(json!({"kind":"sphere","instances":vec![json!({"offset":[0,0,0]});500]})).is_err()
    );
}

#[test]
fn external_material_maps_use_linear_channels_and_require_uvs() {
    let dir = workspace("pbr_maps");
    let mut scene = json!({"pixel_shading":true,"lighting":{"direction":[0,0,-1],"ambient":0,"sky":"#000000","ground":"#000000"},
        "objects":[{"kind":"plane","color":"#808080","material":{"metallic":1,"roughness":1},
        "metallic_roughness":"mr.png","normal_map":"normal.png"}]});
    let read = |scene: &Value| {
        let input = json!({"id":"v","kind":"video","clips":[{"id":"lit","start":0,"duration":1,"scene":scene}]});
        load(&write_with_compositions(&dir, "", &input.to_string()))
    };
    let center = |scene: &Value| colour_at(&read(scene).unwrap(), 0, 160, 90)[0];
    write_png(&dir.join("mr.png"), [0, 255, 0]);
    write_png(&dir.join("normal.png"), [128, 128, 255]);
    let diffuse = center(&scene);
    write_png(&dir.join("mr.png"), [0, 255, 255]);
    assert!(center(&scene) < diffuse - 30);
    write_png(&dir.join("normal.png"), [255, 128, 128]);
    assert!(center(&scene) < 15);
    let obj = &mut scene["objects"][0];
    obj["kind"] = json!("mesh");
    obj["mesh"] = json!({"vertices":[[-1,1,0],[1,1,0],[0,-1,0]],"triangles":[[0,1,2]]});
    assert!(read(&scene).is_err());
}

#[test]
fn offscreen_geometry_casts_local_shadows_and_returns_indirect_light() {
    let dir = workspace("secondary");
    let read = |scene: &Value| {
        let input = json!({"id":"v","kind":"video","clips":[{"id":"lit","start":0,"duration":1,"scene":scene}]});
        load(&write_with_compositions(&dir, "", &input.to_string()))
    };
    let sample = |scene: &Value| colour_at(&read(scene).unwrap(), 0, 160, 90);
    let mut scene = json!({"pixel_shading":true,"objects":[
        {"kind":"plane","size":[0.25,0.25,1],"material":{"roughness":0.1}},
        {"kind":"plane","size":[20,20,1],"depth":-1.2,"color":"#ff0000"}],
        "lighting":{"sky":"#000000","ground":"#000000","ambient":0,"intensity":0,
        "indirect":{"radius":5,"bounce":1,"samples":8}}});
    let [r, g, b] = sample(&scene);
    assert!(r > 130 && g < 10 && b < 10, "{r} {g} {b}");
    scene["lighting"]["indirect"] = json!({"radius":1,"bounce":1});
    assert!(sample(&scene)[0] < 10);
    scene["lighting"]["ambient"] = json!(1);
    scene["lighting"]["indirect"] = json!({"radius":20,"occlusion":1});
    assert!(sample(&scene)[0] < 140);
    scene["objects"][0]["material"]["metallic"] = json!(1);
    scene["lighting"]["indirect"] =
        json!({"radius":5,"reflections":[{"t":0,"v":1},{"t":0.1,"v":0}]});
    let mirror = read(&scene).unwrap();
    let reflected = colour_at(&mirror, 0, 160, 90);
    assert!(reflected[0] > 210 && reflected[1] < 10);
    assert!(colour_at(&mirror, 5, 160, 90)[0] < 10);
    assert_eq!(reflected, colour_at(&mirror, 0, 160, 90));
    for bad in [
        json!({"radius":0}),
        json!({"radius":1,"samples":33}),
        json!({"radius":1,"occlusion":2}),
        json!({"radius":1,"bounce":5}),
        json!({"radius":1,"reflections":-1}),
    ] {
        scene["lighting"]["indirect"] = bad;
        assert!(read(&scene).is_err());
    }
    scene["objects"][0]["material"] = json!({"roughness":1});
    scene["objects"][1] =
        json!({"kind":"box","size":[0.1,0.1,0.1],"position":[0.25,0],"depth":-0.25});
    scene["lighting"] = json!({"sky":"#000000","ground":"#000000","ambient":0,"intensity":0,
        "points":[{"position":[0.5,0],"depth":-0.5,"color":"#ffffff","radius":2,"intensity":8}]});
    assert!(sample(&scene)[0] > 210);
    scene["lighting"]["points"][0]["shadows"] = json!(true);
    assert!(sample(&scene)[0] < 10);
    scene["objects"][1]["opacity"] = json!(0.3);
    assert!(sample(&scene)[0] > 210);
}

#[test]
fn warm_scene_cache_matches_independent_frames_across_seeks_and_lod_changes() {
    let dir = workspace("probe_cache");
    let mut scene = json!({"pixel_shading":true,"objects":[
        {"kind":"plane","size":[1.5,1.5,1],"material":{}},
        {"kind":"sphere","size":[0.25,0.25,0.25],"depth":-0.2,"lod":{"simplify_below":16},
         "color":[{"t":0,"v":"#ff0000"},{"t":0.5,"v":"#00ff00"}],
         "material":{"emission":1}}],
        "camera":{"depth":[{"t":0,"v":-1},{"t":0.4,"v":0.2}]},
        "lighting":{"shadows":true,"indirect":{"spacing":0.1,"adaptive":0.03,"radius":2,"samples":12,"occlusion":1,"bounce":1,"reflections":0.6}}});
    let read = |scene: &Value| {
        let input = json!({"id":"v","kind":"video","clips":[{"id":"probes","start":0,"duration":1,"scene":scene}]});
        load(&write_with_compositions(&dir, "", &input.to_string()))
    };
    let timeline = read(&scene).unwrap();
    let dukcut_core::Source::Scene(source) = &timeline.tracks[0].clips[0].source else {
        panic!()
    };
    let mut cache = dukcut_render::scene::Cache::default();
    for t in [0., 0.1, 0.5, 0.6, 0.25, 0.] {
        let warm = cache.draw(source, t, (96, 54), 0.);
        let cold = dukcut_render::scene::draw(source, t, (96, 54), 0.);
        assert_eq!(warm.layer().planes, cold.layer().planes);
        assert_eq!(warm.layer().alpha, cold.layer().alpha);
    }
    for key in ["spacing", "adaptive"] {
        scene["lighting"]["indirect"][key] = json!(-1);
        assert!(read(&scene).is_err());
        scene["lighting"]["indirect"][key] = json!(0);
    }
}

#[test]
fn cinematic_sampling_is_seekable_and_bounded() {
    let dir = workspace("cinematic");
    let scene = json!({"pixel_shading":true,"temporal_samples":3,
        "focus":{"target":0,"blades":5,"f_stop":1,"samples":4},
        "camera":{"position":[{"t":0,"v":[0,0]},{"t":1,"v":[0.5,0]}]},
        "objects":[{"kind":"box","size":[0.4,0.4,0.2],"material":{"roughness":0.6,"metallic":1}},
            {"kind":"plane","size":[2,2,1],"depth":0.8,"material":{}}],
        "lighting":{"shadows":true,"shadow_softness":2,
            "atmosphere":{"density":0.25,"horizon":"#202020","scattering":1},
            "indirect":{"radius":3,"reflections":1,"reflection_samples":4}}});
    let read = |s: &Value| {
        let input = json!({"id":"v","kind":"video","clips":[{"id":"cinema","start":0,"duration":1,"scene":s}]});
        load(&write_with_compositions(&dir, "", &input.to_string()))
    };
    let timeline = read(&scene).unwrap();
    let dukcut_core::Source::Scene(source) = &timeline.tracks[0].clips[0].source else {
        panic!()
    };
    let mut cache = dukcut_render::scene::Cache::default();
    let frame = cache.draw(source, 0.4, (64, 36), 0.1);
    let other = cache.draw(source, 0.7, (64, 36), 0.1);
    assert_ne!(frame.layer().planes, other.layer().planes);
    assert_eq!(
        frame.layer().planes,
        cache.draw(source, 0.4, (64, 36), 0.1).layer().planes
    );
    assert_ne!(
        frame.layer().planes,
        cache.draw(source, 0.4, (64, 36), 0.).layer().planes
    );
    let mut adaptive = scene.clone();
    adaptive["temporal_tolerance"] = json!(0.02);
    adaptive["lighting"]["indirect"]["reflection_tolerance"] = json!(0.03);
    adaptive["lighting"]["atmosphere"]["scattering_samples"] = json!(4);
    let optimized = read(&adaptive).unwrap();
    let dukcut_core::Source::Scene(fast) = &optimized.tracks[0].clips[0].source else {
        panic!()
    };
    let mut warm = dukcut_render::scene::Cache::default();
    for t in [0.4, 0.75, 0.4] {
        let current = warm.draw(fast, t, (66, 38), 0.1);
        let cold = dukcut_render::scene::draw(fast, t, (66, 38), 0.1);
        assert_eq!(current.layer().planes, cold.layer().planes);
        assert_eq!(current.layer().alpha, cold.layer().alpha);
    }
    for (path, bad) in [
        ("/temporal_samples", 0),
        ("/temporal_tolerance", 2),
        ("/lighting/indirect/reflection_tolerance", -1),
        ("/lighting/atmosphere/scattering_samples", 17),
        ("/temporal_samples", 17),
        ("/focus/blades", 2),
        ("/lighting/atmosphere/scattering", 5),
        ("/lighting/shadow_softness", -1),
        ("/lighting/indirect/reflection_samples", 17),
    ] {
        let mut invalid = adaptive.clone();
        *invalid.pointer_mut(path).unwrap() = json!(bad);
        assert!(read(&invalid).is_err(), "{path}");
    }
}

#[test]
fn glossy_reflections_spread_a_small_emitter_and_air_adds_light() {
    let dir = workspace("glossy");
    let sample = |s: &Value| {
        let input = json!({"id":"v","kind":"video","clips":[{"id":"cinema","start":0,"duration":1,"scene":s}]});
        let timeline = load(&write_with_compositions(&dir, "", &input.to_string())).unwrap();
        colour_at(&timeline, 0, 160, 90)[0]
    };
    let mut scene = json!({"pixel_shading":true,"objects":[
        {"kind":"plane","size":[0.2,0.2,1],"material":{"roughness":0.65,"metallic":1}},
        {"kind":"plane","size":[0.12,0.12,1],"depth":-1.2,"color":"#ff0000"}],
        "lighting":{"sky":"#000000","ground":"#000000","ambient":0,"intensity":0,
        "indirect":{"radius":5,"reflections":1}}});
    let mirror = sample(&scene);
    scene["lighting"]["indirect"]["reflection_samples"] = json!(8);
    assert!(mirror > sample(&scene) + 50);
    scene["objects"][0]["color"] = json!("#000000");
    scene["objects"][0]["material"] = Value::Null;
    scene["lighting"]["intensity"] = json!(2);
    scene["lighting"]["atmosphere"] = json!({"horizon":"#000000","density":0.5});
    let dark = sample(&scene);
    scene["lighting"]["atmosphere"]["scattering"] = json!(1);
    assert!(sample(&scene) > dark + 20);
}

#[test]
fn hdr_lights_surfaces_rotates_and_invalidates_cached_frames() {
    let dir = workspace("studio_hdri");
    let file = dir.join("studio.hdr");
    let scene = json!({"objects":[{"kind":"plane","size":[0.25,0.25,1],"material":{"roughness":1}}],
        "lighting":{"intensity":0,"ambient":0,"environment":{"path":"studio.hdr","background":true,
        "rotation":[{"t":0,"v":0},{"t":0.1,"v":180}]}}});
    let input = json!({"id":"v","kind":"video","clips":[{"id":"studio","start":0,"duration":0.2,"scene":scene}]});
    let path = write_with_compositions(&dir, "", &input.to_string());
    let write = |a: [u8; 4], b: [u8; 4]| {
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 4\n".to_vec();
        for p in [a, b, b, a] {
            bytes.extend(p);
        }
        std::fs::write(&file, bytes).unwrap();
    };
    std::fs::write(&file, b"bad").unwrap();
    assert_eq!(load(&path).unwrap_err()[0].code, "asset_unreadable");
    let red = [128, 0, 0, 130];
    let blue = [0, 0, 128, 130];
    write(red, red);
    let a = load(&path).unwrap();
    assert!(colour_at(&a, 0, 160, 90)[0] > 225);
    write(red, blue);
    let b = load(&path).unwrap();
    assert_eq!(dukcut_core::diff::changed_frames(&a, &b), [0..6]);
    assert!(colour_at(&b, 0, 160, 20)[2] > 235);
    assert!(colour_at(&b, 4, 160, 20)[0] > 235);
}

#[test]
fn glass_reveals_geometry_through_two_interfaces_and_material_ranges_are_checked() {
    let dir = workspace("solid_glass");
    let mut scene = json!({"pixel_shading":true,"objects":[
        {"kind":"sphere","size":[0.5,0.5,0.5],"material":{"transmission":1,"ior":1.5,"clearcoat":0.2,"clearcoat_roughness":0.2,"anisotropy":0.4}},
        {"kind":"plane","size":[1.5,1.5,1],"depth":0.6,"color":"#ff0000"}],
        "lighting":{"intensity":0,"ambient":0,"sky":"#000000","ground":"#000000"}});
    let read = |s: &Value| {
        let input = json!({"id":"v","kind":"video","clips":[{"id":"ball","start":0,"duration":0.2,"scene":s}]});
        load(&write_with_compositions(&dir, "", &input.to_string()))
    };
    let clear = read(&scene).unwrap();
    let [r, g, b] = colour_at(&clear, 0, 160, 90);
    assert!(r > 220 && g < 12 && b < 12, "{r} {g} {b}");
    scene["objects"][0]["material"]["transmission"] = json!(0);
    assert!(colour_at(&read(&scene).unwrap(), 0, 160, 90)[0] < 10);
    for (field, value) in [
        ("transmission", 2),
        ("ior", 0),
        ("clearcoat", -1),
        ("clearcoat_roughness", 2),
        ("anisotropy", -2),
    ] {
        let mut invalid = scene.clone();
        invalid["objects"][0]["material"][field] = json!(value);
        assert!(read(&invalid).is_err(), "{field}");
    }
}

#[test]
fn brushed_highlights_follow_uv_axes_and_coat_adds_a_second_lobe() {
    let dir = workspace("brushed");
    let sample = |material: Value| {
        let scene = json!({"pixel_shading":true,"objects":[{"kind":"plane","size":[0.25,0.25,1],
            "material":material}],"lighting":{"intensity":0.35,"direction":[0.35,0,-1],
            "ambient":0,"ground":"#000000","sky":"#000000"}});
        let input = json!({"id":"v","kind":"video","clips":[{"id":"panel","start":0,"duration":0.2,"scene":scene}]});
        let timeline = load(&write_with_compositions(&dir, "", &input.to_string())).unwrap();
        colour_at(&timeline, 0, 160, 90)[0]
    };
    let brushed = |axis: f32| sample(json!({"roughness":0.32,"metallic":1,"anisotropy":axis}));
    assert!(brushed(0.9) > brushed(-0.9) + 40);
    let coat = |amount: f32| {
        sample(json!({"roughness":1,"metallic":1,"clearcoat":amount,"clearcoat_roughness":0.4}))
    };
    assert!(coat(1.) > coat(0.) + 5);
}

#[test]
fn deforming_mesh_is_seekable_even_when_the_object_pose_is_static() {
    let dir = workspace("deforming");
    let mut o = json!({"kind":"sphere","size":[0.55,0.55,0.55],"material":{},
        "deform":{"twist":90,"amplitude":0.16,"frequency":2,"phase":[{"t":0,"v":0},{"t":0.2,"v":0.5}]}});
    let read = |o: &Value| load(&write_with_compositions(&dir, "", &track(vec![o.clone()])));
    let timeline = read(&o).unwrap();
    let dukcut_core::Source::Scene(source) = &timeline.tracks[0].clips[0].source else {
        panic!()
    };
    let mut cache = dukcut_render::scene::Cache::default();
    let a = cache.draw(source, 0., (96, 54), 0.);
    let b = cache.draw(source, 0.1, (96, 54), 0.);
    assert_ne!(a.layer().planes, b.layer().planes);
    assert_eq!(
        a.layer().planes,
        cache.draw(source, 0., (96, 54), 0.).layer().planes
    );
    o["deform"]["frequency"] = json!(1001);
    assert!(read(&o).is_err());
}

#[test]
fn simulated_geometry_replays_and_rejects_excessive_work() {
    let dir = workspace("dynamics");
    let read = |o: &Value| load(&write_with_compositions(&dir, "", &track(vec![o.clone()])));
    let mut fabric = json!({"kind":"plane","size":[0.6,0.6,1],"cloth":{"columns":6,"rows":8,"gravity":[0,2,0],"wind":[12,0,2],"duration":1,"pin":"top"}});
    let mut group = json!({"kind":"box","size":[0.2,0.2,0.2],"instances":[{"offset":[0.25,0,0],"spring":{"from":[-0.25,0,0],"frequency":3,"damping":0.55}}]});
    let mut spray = json!({"kind":"particles","size":[0.1,0.1,0.1],"emitter":{"seed":2,"rate":100,"burst":8,"life":0.5,"radius":0.06,"dynamics":{"fields":[{"center":[0.4,0,0],"radius":1,"swirl":5}]}}});
    for o in [&fabric, &group, &spray] {
        let timeline = read(o).unwrap();
        let dukcut_core::Source::Scene(source) = &timeline.tracks[0].clips[0].source else {
            panic!()
        };
        let mut cache = dukcut_render::scene::Cache::default();
        let start = cache.draw(source, 0., (96, 54), 0.);
        let mid = cache.draw(source, 0.137, (96, 54), 0.);
        assert_ne!(start.layer().planes, mid.layer().planes);
        cache.draw(source, 0.8, (96, 54), 0.);
        assert_eq!(
            mid.layer().planes,
            cache.draw(source, 0.137, (96, 54), 0.).layer().planes
        );
        if o == &spray {
            assert_eq!(
                start.layer().planes,
                cache.draw(source, 0.8, (96, 54), 0.).layer().planes
            );
        }
    }
    fabric["cloth"]["rows"] = json!(100);
    group["instances"][0]["spring"]["damping"] = json!(-1);
    spray["emitter"]["dynamics"]["colliders"] =
        json!([{"kind":"sphere","center":[0,0,0],"radius":0}]);
    for o in [&fabric, &group, &spray] {
        assert!(read(o).is_err());
    }
    spray["emitter"]["dynamics"] = json!({});
    spray["emitter"]["burst"] = json!(4096);
    spray["emitter"]["life"] = json!(30);
    assert!(read(&spray).is_err());
}
