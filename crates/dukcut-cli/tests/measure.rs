//! Verify that layout sees the same text sprites through stdin and a file.
mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{ok, run, workspace};
use serde_json::Value;

#[test]
fn measures_wrapping_before_placement_and_skips_shapes() {
    let dir = workspace("measure-text");
    let project = r#"{
      "version":1, "output":{"width":640,"height":360,"fps":24}, "assets":{},
      "tracks":[{"id":"v","kind":"video","clips":[
        {"id":"short","start":0,"duration":1,"text":{"content":"April payments"}},
        {"id":"scaled","start":1,"duration":1,"scale":2,"text":{"content":"April payments"}},
        {"id":"wrapped","start":2,"duration":1,"text":{"content":"April payments","max_width":0.12}},
        {"id":"box","start":3,"duration":1,"shape":{"size":[0.5,0.5]}}
      ]}]
    }"#;
    std::fs::write(dir.join("p.json"), project).unwrap();
    let answer = ok(&dir, &["measure", "p.json"]);
    let texts = answer["texts"].as_array().unwrap();
    assert_eq!(texts.len(), 3);
    assert_eq!(texts[0]["id"], "short");
    assert_eq!(texts[0]["width"], texts[1]["width"]);
    assert!(texts[2]["height"].as_u64().unwrap() > texts[0]["height"].as_u64().unwrap());

    let mut child = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(&dir)
        .env("DUKCUT_LOG", "off")
        .args(["--json", "measure", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(project.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        answer
    );
    assert_eq!(run(&dir, &["measure", "missing.json"]).0, 2);
}
