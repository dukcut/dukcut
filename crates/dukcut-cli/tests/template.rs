//! The `template` command, run as a caller would run it.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

const TEMPLATE: &str = r##"{
  "$vars": {"label": {"description": "Color name"}, "color": {}, "hold": {"default": 2}},
  "version": 1,
  "output": {"width": 320, "height": 180, "fps": 30},
  "assets": {},
  "tracks": [{"id": "v", "kind": "video", "clips": [
    {"id": "card-{{label}}", "shape": {"size": [1, 1], "color": "{{color}}"}, "start": 0, "duration": "{{hold}}"}]}]
}"##;

fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("card.json"), TEMPLATE).unwrap();
    dir
}

/// Runs `dukcut --json template card.json …` and returns its exit code and answer.
fn run(dir: &Path, arguments: &[&str]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .args(["--json", "template", "card.json"])
        .args(arguments)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (
        output.status.code().unwrap(),
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("not JSON: {text}")),
    )
}

#[test]
fn one_set_of_values_makes_one_project() {
    let dir = workspace("template-one");
    let (code, answer) = run(
        &dir,
        &[
            "--set",
            "label=red",
            "--set",
            "color=#ff0000",
            "--set",
            "hold=1.5",
            "-o",
            "red.json",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["projects"][0]["summary"]["frames"], json!(45));
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("red.json")).unwrap()).unwrap();
    let clip = &saved["tracks"][0]["clips"][0];
    assert_eq!(clip["id"], json!("card-red"));
    assert_eq!(clip["duration"], json!(1.5));
    assert_eq!(clip["shape"]["color"], json!("#ff0000"));
    assert!(saved.get("$vars").is_none());

    // Without --output the project comes back in the answer.
    let (code, answer) = run(&dir, &["--set", "label=red", "--set", "color=#ff0000"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        answer["projects"][0]["project"]["tracks"][0]["clips"][0]["duration"],
        json!(2.0)
    );

    let (code, answer) = run(&dir, &["--list"]);
    assert_eq!(code, 0);
    let names: Vec<&str> = answer["variables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variable| variable["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["color", "hold", "label"]);
    assert_eq!(answer["variables"][1]["required"], json!(false));
}

#[test]
fn a_list_of_values_makes_a_project_each_or_none_at_all() {
    let dir = workspace("template-many");
    let rows = json!([{"label": "red", "color": "#ff0000"}, {"label": "blue", "color": "#0000ff", "hold": 3}]);
    std::fs::write(dir.join("rows.json"), rows.to_string()).unwrap();
    let (code, answer) = run(
        &dir,
        &["--vars", "rows.json", "-o", "{{index}}-{{label}}.json"],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["projects"][1]["path"], json!("2-blue.json"));
    assert_eq!(answer["projects"][1]["summary"]["frames"], json!(90));
    assert!(dir.join("1-red.json").is_file());

    // The second row is wrong in two ways: nothing is written for either.
    let rows =
        json!([{"label": "green", "color": "#00ff00"}, {"label": "bad", "colour": "#000000"}]);
    std::fs::write(dir.join("rows.json"), rows.to_string()).unwrap();
    let (code, answer) = run(&dir, &["--vars", "rows.json", "-o", "{{label}}.json"]);
    assert_eq!(code, 2, "{answer}");
    assert_eq!(answer["issues"].as_array().unwrap().len(), 2);
    assert!(
        answer["issues"][0]["message"]
            .as_str()
            .unwrap()
            .starts_with("set 2: unknown variable \"colour\"")
    );
    assert!(!dir.join("green.json").exists());

    // A value that fills in but makes an invalid project is refused too.
    let (code, answer) = run(
        &dir,
        &["--set", "label=x", "--set", "color=red", "-o", "x.json"],
    );
    assert_eq!(code, 2, "{answer}");
    assert_eq!(answer["issues"][0]["code"], json!("invalid_project"));
    assert!(!dir.join("x.json").exists());
}
