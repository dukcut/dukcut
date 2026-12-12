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
    doc["extensionsRequired"] = json!(["unknown"]);
    write(&doc);
    assert_eq!(load(&path).unwrap_err()[0].code, "asset_unreadable");
}
