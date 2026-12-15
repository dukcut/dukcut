mod common;

use common::{TestDir, ok, text};
use serde_json::json;

#[test]
fn reports_this_build_and_its_agent_options_without_a_project() {
    let dir = TestDir::new("capabilities-build");
    let answer = ok(&dir, &["capabilities"]);
    assert_eq!(answer["ok"], true);
    assert_eq!(answer["version"], env!("CARGO_PKG_VERSION"));
    let features = answer["features"].as_array().unwrap();
    assert_eq!(
        features.contains(&json!("whisper")),
        cfg!(feature = "whisper")
    );
    assert_eq!(
        features.contains(&json!("static-ffmpeg")),
        cfg!(feature = "static-ffmpeg")
    );

    let commands = answer["commands"].as_array().unwrap();
    for name in [
        "capabilities",
        "context",
        "edit",
        "schema",
        "templates find",
    ] {
        assert!(commands.contains(&json!(name)), "{name}");
    }
    assert!(!commands.contains(&json!("global")));
    let options = &answer["options"];
    assert_eq!(options["global"], json!(["--json", "--progress"]));
    for flag in [
        "--dry-run",
        "--if-revision",
        "--idempotency-key",
        "--preview",
    ] {
        assert!(options["edit"].as_array().unwrap().contains(&json!(flag)));
    }
    for flag in ["--op", "--command", "--section", "--compact"] {
        assert!(options["schema"].as_array().unwrap().contains(&json!(flag)));
    }
    let human = text(&dir, &["capabilities"]);
    assert!(human.contains(env!("CARGO_PKG_VERSION")));
    assert!(human.contains("--if-revision"));
    assert!(human.contains("trim"));
}

#[test]
fn capabilities_match_the_edit_and_answer_schemas() {
    let dir = TestDir::new("capabilities-schemas");
    let answer = ok(&dir, &["capabilities"]);
    let schema = ok(&dir, &["schema", "--ops"]);
    let mut ops: Vec<_> = schema["$defs"]["Op"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| op["properties"]["op"]["const"].as_str().unwrap())
        .collect();
    ops.sort();
    assert_eq!(answer["ops"], json!(ops));

    let answers = ok(&dir, &["schema", "--answers"]);
    let scoped = ok(&dir, &["schema", "--command", "capabilities"]);
    let reference = answers["properties"]["capabilities"]["$ref"]
        .as_str()
        .unwrap();
    assert_eq!(
        scoped["properties"],
        answers.pointer(&reference[1..]).unwrap()["properties"]
    );
    for key in answer.as_object().unwrap().keys() {
        assert!(scoped["required"].as_array().unwrap().contains(&json!(key)));
    }
}
