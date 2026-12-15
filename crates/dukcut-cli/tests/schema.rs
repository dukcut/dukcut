mod common;

use common::{TestDir, ok, run, text};
use serde_json::Value;

#[test]
fn one_operation_is_an_object_and_compact_only_changes_formatting() {
    let dir = TestDir::new("schema-op");
    let pretty = text(&dir, &["schema", "--op", "trim"]);
    let compact = text(&dir, &["schema", "--compact", "--op", "trim"]);
    assert!(pretty.lines().count() > 1);
    assert_eq!(compact.lines().count(), 1);
    let op: Value = serde_json::from_str(&compact).unwrap();
    assert_eq!(op, serde_json::from_str::<Value>(&pretty).unwrap());
    assert_eq!(op["properties"]["op"]["const"], "trim");
    assert_eq!(op["properties"]["head"]["type"], "number");
    assert!(op.get("$defs").is_none());
}

#[test]
fn command_answers_match_the_full_schema() {
    let dir = TestDir::new("schema-command");
    let answers = ok(&dir, &["schema", "--answers", "--compact"]);
    for name in ["render", "words --find", "context"] {
        let answer = ok(&dir, &["schema", "--command", name]);
        let reference = answers["properties"][name]["$ref"].as_str().unwrap();
        let definition = answers.pointer(&reference[1..]).unwrap();
        assert_eq!(answer["properties"], definition["properties"]);
        assert_eq!(answer["required"], definition["required"]);
        assert_eq!(answer["$schema"], answers["$schema"]);
        check_refs(&answer, &answer);
    }
}

fn check_refs(root: &Value, node: &Value) {
    if let Some(reference) = node["$ref"].as_str() {
        assert!(root.pointer(&reference[1..]).is_some(), "{reference}");
    }
    match node {
        Value::Object(fields) => fields.values().for_each(|child| check_refs(root, child)),
        Value::Array(items) => items.iter().for_each(|child| check_refs(root, child)),
        _ => {}
    }
}

#[test]
fn sections_include_transitive_references_and_skip_unrelated_definitions() {
    let dir = TestDir::new("schema-section");
    let section = ok(&dir, &["schema", "--section", "text"]);
    let project = ok(&dir, &["schema"]);
    assert_eq!(
        section["properties"],
        project["$defs"]["Text"]["properties"]
    );
    assert!(!section["$defs"].as_object().unwrap().is_empty());
    assert!(section["$defs"].get("Track").is_none());
    check_refs(&section, &section);
    let tracks = ok(&dir, &["schema", "--section", "tracks"]);
    assert_eq!(tracks["type"], "array");
    check_refs(&tracks, &tracks);

    let field = ok(&dir, &["schema", "--section", "metadata"]);
    let definition = ok(&dir, &["schema", "--section", "Metadata"]);
    assert_eq!(field["anyOf"], project["properties"]["metadata"]["anyOf"]);
    assert!(field["anyOf"].is_array());
    assert_eq!(definition["type"], "object");
}

#[test]
fn selectors_are_mutually_exclusive_and_reject_unknown_names() {
    let dir = TestDir::new("schema-invalid");
    for flag in ["--section", "--op", "--command"] {
        let (code, answer) = run(&dir, &["schema", flag, "nonexistent"]);
        assert_eq!(code, 2);
        let issue = &answer["issues"][0];
        assert!(issue["message"].as_str().unwrap().contains("nonexistent"));
        assert!(issue["hint"].as_str().unwrap().contains("dukcut schema"));
    }
    assert_eq!(run(&dir, &["schema", "--ops", "--section", "text"]).0, 2);
}
