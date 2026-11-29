//! The run log: a JSON line per run, with what a render measured and why a
//! run failed, and none when it is turned off.

mod common;

use std::path::Path;
use std::process::Command;

use common::workspace;
use serde_json::Value;

/// Runs `dukcut` in `dir` with `DUKCUT_LOG` set to `log`, for its exit code.
fn dukcut(dir: &Path, log: &str, arguments: &[&str]) -> i32 {
    Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .env("DUKCUT_LOG", log)
        .args(arguments)
        .output()
        .unwrap()
        .status
        .code()
        .unwrap()
}

fn lines(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log.join("runs.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn every_run_leaves_a_line_with_its_outcome_and_metrics() {
    let dir = workspace("runlog");
    let log = dir.join("log");
    let logged = log.to_str().unwrap();
    std::fs::write(
        dir.join("p.json"),
        r##"{"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
            "tracks": [{"id": "v", "kind": "video", "clips": [
              {"id": "red", "start": 0, "duration": 0.5,
               "shape": {"size": [1, 1], "color": "#ff0000"}}]}]}"##,
    )
    .unwrap();
    std::fs::write(dir.join("bad.json"), r#"{"version": 1, "tracks": 3}"#).unwrap();

    assert_eq!(
        dukcut(&dir, logged, &["render", "p.json", "-o", "out.mp4"]),
        0
    );
    assert_eq!(dukcut(&dir, logged, &["--json", "validate", "bad.json"]), 2);
    assert_eq!(dukcut(&dir, logged, &["probe", "missing.mp4"]), 1);
    assert_eq!(dukcut(&dir, logged, &["render", "--no-such-flag"]), 2);
    assert_eq!(dukcut(&dir, logged, &["--version"]), 0);

    let runs = lines(&log);
    let commands: Vec<(&str, i64)> = runs
        .iter()
        .map(|line| {
            (
                line["command"].as_str().unwrap(),
                line["exit"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        commands,
        [("render", 0), ("validate", 2), ("probe", 1), ("", 2)],
        "--version is not a run worth logging"
    );

    let render = &runs[0];
    assert_eq!(
        render["args"],
        serde_json::json!(["render", "p.json", "-o", "out.mp4"])
    );
    assert_eq!(render["cwd"], dir.canonicalize().unwrap().to_str().unwrap());
    assert!(render["time"].as_str().unwrap().ends_with('Z'), "{render}");
    assert!(render.get("error").is_none(), "{render}");
    let metrics = &render["metrics"];
    assert_eq!(metrics["frames"], 15, "{metrics}");
    assert_eq!(metrics["encoded_frames"], 15, "{metrics}");
    assert_eq!(metrics["pieces"], 1, "{metrics}");
    assert_eq!(metrics["workers"], 1, "{metrics}");
    let bytes = std::fs::metadata(dir.join("out.mp4")).unwrap().len();
    assert_eq!(metrics["bytes"], bytes, "{metrics}");

    let invalid = &runs[1];
    assert!(
        !invalid["issues"].as_array().unwrap().is_empty(),
        "{invalid}"
    );
    assert!(invalid["issues"][0]["code"].is_string(), "{invalid}");
    assert!(runs[2]["error"].as_str().unwrap().contains("missing.mp4"));
    assert!(
        runs[3]["error"]
            .as_str()
            .unwrap()
            .contains("--no-such-flag")
    );
    assert!(runs[2].get("metrics").is_none());

    // Turned off, nothing is written.
    assert_eq!(dukcut(&dir, "off", &["validate", "p.json"]), 0);
    assert_eq!(lines(&log).len(), 4);
}
