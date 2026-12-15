//! Project edits run in separate CLI processes, as they would for callers.
use std::fs;
use std::process::{Command, Stdio};

use dukcut_core::sha256;
use serde_json::{Value, json};

use crate::common::{TestDir, ok, run};

const PROJECT: &str = r##"{"version":1,"output":{"width":160,"height":90,"fps":30},
  "tracks":[{"id":"v","kind":"video","clips":[
    {"id":"red","shape":{"size":[1,1],"color":"#ff0000"},"start":0,"duration":4}
  ]}]}"##;
const TRIM: &str = r#"{"op":"trim","clip":"red","tail":1}"#;
const COLOR: &str = r##"{"op":"set","clip":"red","fields":{"shape.color":"#0000ff"}}"##;

fn project(name: &str) -> TestDir {
    let dir = TestDir::new(name);
    fs::write(dir.join("p.json"), PROJECT).unwrap();
    dir
}

#[test]
fn retries_precede_revision_checks_and_survive_undo() {
    let dir = project("transaction-retry");
    let original = sha256::hex(PROJECT.as_bytes());
    assert_eq!(ok(&dir, &["describe", "p.json"])["revision"], original);
    let mut args = vec![
        "edit",
        "p.json",
        TRIM,
        "--idempotency-key",
        "one",
        "--if-revision",
        &original,
    ];
    args.push("--dry-run");
    let dry = ok(&dir, &args);
    assert_eq!(dry["revision"], original);
    assert_eq!(dry["saved"], false);
    assert!(!dir.join(".dukcut/history").exists());
    args.pop();
    let first = ok(&dir, &args);
    assert_eq!(first["saved"], true);
    assert_eq!(first["replayed"], false);
    let after = fs::read(dir.join("p.json")).unwrap();
    assert_eq!(first["revision"], sha256::hex(&after));
    assert_ne!(first["revision"], original);
    args[2] = r#"[{ "tail":1, "op":"trim", "clip":"red" }]"#;
    let replay = ok(&dir, &args);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["saved"], false);
    assert_eq!(replay["changes"], json!([]));
    assert_eq!(replay["revision"], first["revision"]);

    args[2] = COLOR;
    let (code, conflict) = run(&dir, &args);
    assert_eq!(code, 2);
    assert_eq!(conflict["issues"][0]["code"], "idempotency_conflict");
    args[4] = "two";
    let (code, stale) = run(&dir, &args);
    assert_eq!(code, 2);
    assert_eq!(stale["issues"][0]["code"], "revision_conflict");
    assert_eq!(fs::read(dir.join("p.json")).unwrap(), after);

    assert_eq!(ok(&dir, &["undo", "p.json"])["moved"], true);
    assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
    let replay = ok(&dir, &["edit", "p.json", TRIM, "--idempotency-key", "one"]);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["revision"], original);
    assert_eq!(ok(&dir, &["undo", "p.json"])["moved"], false);
    assert_eq!(ok(&dir, &["redo", "p.json"])["moved"], true);
    assert_eq!(fs::read(dir.join("p.json")).unwrap(), after);
}

#[test]
fn preview_and_history_failures_do_not_apply_edits_or_consume_keys() {
    let dir = project("transaction-failure");
    let args = ["edit", "p.json", COLOR, "--idempotency-key", "color"];
    fs::write(dir.join("blocked"), "file").unwrap();
    for extra in [
        vec!["--preview", "blocked/x.png"],
        vec!["--preview", "./p.json", "--dry-run"],
        vec!["--preview", ".dukcut/history/p.json/lock"],
    ] {
        let (code, answer) = run(&dir, &[&args[..], &extra].concat());
        assert_ne!(code, 0, "{answer}");
        assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
    }
    let blocked = dir.join(".dukcut/history/p.json/v2/00001.json");
    fs::create_dir_all(&blocked).unwrap();
    let (code, answer) = run(&dir, &args);
    assert_ne!(code, 0, "{answer}");
    assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
    fs::remove_dir(blocked).unwrap();
    let with_preview = [&args[..], &["--preview", "nested/pictures/edit.png"]].concat();
    let saved = ok(&dir, &with_preview);
    assert_eq!(saved["saved"], true);
    assert!(dir.join("nested/pictures/edit.png").is_file());
    ok(&dir, &["undo", "p.json"]);
    assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
    assert_eq!(ok(&dir, &["undo", "p.json"])["moved"], false);
}

#[test]
fn simultaneous_edit_processes_keep_every_change_once() {
    let dir = project("transaction-concurrent");
    let children: Vec<_> = (0..8)
        .map(|index| {
            let marker = format!("m{}", index / 2);
            let op = json!({"op":"add_marker", "at":1, "id":marker});
            Command::new(env!("CARGO_BIN_EXE_dukcut"))
                .current_dir(&dir)
                .env("DUKCUT_LOG", "off")
                .args([
                    "--json",
                    "edit",
                    "p.json",
                    &op.to_string(),
                    "--idempotency-key",
                    &marker,
                ])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut saved = 0;
    for child in children {
        let output = child.wait_with_output().unwrap();
        let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(output.status.success(), "{answer}");
        if answer["saved"] == true {
            saved += 1;
        } else {
            assert_eq!(answer["replayed"], true);
        }
    }
    assert_eq!(saved, 4);
    let markers = ok(&dir, &["markers", "p.json"]);
    assert_eq!(markers["markers"].as_array().unwrap().len(), 4);
    for _ in 0..4 {
        assert_eq!(ok(&dir, &["undo", "p.json"])["moved"], true);
    }
    assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
}

#[test]
fn a_successful_no_op_records_the_key_without_an_undo_step() {
    let dir = project("transaction-noop");
    let args = ["edit", "p.json", "[]", "--idempotency-key", "noop"];
    let answer = ok(&dir, &args);
    assert_eq!(answer["saved"], false);
    assert_eq!(answer["replayed"], false);
    assert_eq!(ok(&dir, &args)["replayed"], true);
    assert_eq!(ok(&dir, &["undo", "p.json"])["moved"], false);
    assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
}

#[cfg(unix)]
#[test]
fn preview_cannot_truncate_a_link_to_the_project() {
    let dir = project("transaction-alias");
    std::os::unix::fs::symlink("p.json", dir.join("alias")).unwrap();
    fs::hard_link(dir.join("p.json"), dir.join("hard")).unwrap();
    for alias in ["alias", "hard"] {
        let (code, _) = run(
            &dir,
            &["edit", "p.json", COLOR, "--preview", alias, "--dry-run"],
        );
        assert_ne!(code, 0);
        assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
    }
    ok(&dir, &["edit", "alias", COLOR]);
    assert!(dir.join("alias").is_symlink());
    assert_ne!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
    ok(&dir, &["undo", "p.json"]);
    assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
}

#[test]
fn a_sequence_rate_change_is_saved_even_without_a_display_diff() {
    let dir = project("transaction-fps");
    ok(
        &dir,
        &["frame", "p.json", "--at", "0", "-o", "shot_0001.png"],
    );
    let mut p: Value = serde_json::from_str(PROJECT).unwrap();
    p["assets"] = json!({"seq":{"path":"shot_%04d.png","fps":24}});
    fs::write(dir.join("p.json"), p.to_string()).unwrap();
    let args = [
        "edit",
        "p.json",
        r#"{"op":"set_asset","id":"seq","fields":{"fps":25}}"#,
        "--idempotency-key",
        "rate",
    ];
    let edited = ok(&dir, &args);
    assert_eq!(edited["saved"], true);
    let saved: Value = serde_json::from_slice(&fs::read(dir.join("p.json")).unwrap()).unwrap();
    assert_eq!(saved["assets"]["seq"]["fps"], 25);
    assert_eq!(ok(&dir, &args)["replayed"], true);
}

#[test]
fn replay_acknowledges_a_commit_when_media_disappears() {
    let dir = project("transaction-invalid-replay");
    ok(&dir, &["frame", "p.json", "--at", "0", "-o", "still.png"]);
    let mut p: Value = serde_json::from_str(PROJECT).unwrap();
    p["assets"] = json!({"still":{"path":"still.png"}});
    p["tracks"][0]["clips"][0] = json!({"id":"red","asset":"still","start":0,"duration":4});
    fs::write(dir.join("p.json"), p.to_string()).unwrap();
    let args = ["edit", "p.json", TRIM, "--idempotency-key", "once"];
    let first = ok(&dir, &args);
    fs::remove_file(dir.join("still.png")).unwrap();
    let saved = fs::read(dir.join("p.json")).unwrap();
    let replay = ok(&dir, &args);
    assert_eq!(replay["replayed"], true);
    assert!(first["receipt"].is_string());
    assert_eq!(replay["receipt"], first["receipt"]);
    assert!(replay.get("summary").is_none());
    assert!(replay["issues"][0]["code"].is_string());
    assert_eq!(run(&dir, &["edit", "p.json", TRIM]).0, 2);
    assert_eq!(fs::read(dir.join("p.json")).unwrap(), saved);
}

#[test]
fn no_image_leaves_preview_paths_alone() {
    let dir = project("transaction-no-preview");
    for path in ["missing/preview.png", "p.json"] {
        let result = ok(
            &dir,
            &["edit", "p.json", "[]", "--preview", path, "--dry-run"],
        );
        assert!(result["preview"].is_null());
    }
    assert!(!dir.join("missing").exists());
    assert!(!dir.join(".dukcut/history").exists());
}

#[cfg(unix)]
#[test]
fn preview_cannot_overwrite_symlinked_history() {
    let dir = project("transaction-history-link");
    fs::create_dir_all(dir.join(".dukcut")).unwrap();
    fs::create_dir(dir.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join(".dukcut/history")).unwrap();
    ok(&dir, &["edit", "p.json", TRIM]);
    let path = "elsewhere/p.json/v2/head";
    let before = fs::read(dir.join(path)).unwrap();
    assert_ne!(
        run(
            &dir,
            &["edit", "p.json", COLOR, "--preview", path, "--dry-run"]
        )
        .0,
        0
    );
    assert_eq!(fs::read(dir.join(path)).unwrap(), before);
}

#[test]
fn preview_replaces_a_hard_link_without_changing_the_snapshot() {
    let dir = project("transaction-preview-snapshot");
    ok(&dir, &["edit", "p.json", TRIM]);
    let snapshot = dir.join(".dukcut/history/p.json/v2/00000.json");
    fs::hard_link(&snapshot, dir.join("alias.png")).unwrap();
    ok(
        &dir,
        &[
            "edit",
            "p.json",
            COLOR,
            "--preview",
            "alias.png",
            "--dry-run",
        ],
    );
    assert_eq!(fs::read_to_string(snapshot).unwrap(), PROJECT);
    assert!(
        fs::read(dir.join("alias.png"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );
    ok(&dir, &["undo", "p.json"]);
    assert_eq!(fs::read_to_string(dir.join("p.json")).unwrap(), PROJECT);
}

#[cfg(unix)]
#[test]
fn first_upgrade_imports_legacy_history_from_the_symlink_spelling() {
    let dir = project("legacy-alias");
    std::os::unix::fs::symlink("p.json", dir.join("alias.json")).unwrap();
    let legacy = dir.join(".dukcut/history/alias.json");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("head"), "1").unwrap();
    for (index, duration) in [3, 4, 5].into_iter().enumerate() {
        fs::write(
            legacy.join(format!("{index:05}.json")),
            PROJECT.replace("duration\":4", &format!("duration\":{duration}")),
        )
        .unwrap();
    }
    ok(
        &dir,
        &["edit", "alias.json", "[]", "--idempotency-key", "key"],
    );
    ok(&dir, &["redo", "p.json"]);
    assert_eq!(
        fs::read(dir.join("p.json")).unwrap(),
        fs::read(legacy.join("00002.json")).unwrap()
    );
    ok(&dir, &["undo", "alias.json"]);
    ok(&dir, &["undo", "p.json"]);
    assert_eq!(
        fs::read(dir.join("p.json")).unwrap(),
        fs::read(legacy.join("00000.json")).unwrap()
    );
    assert_eq!(fs::read_to_string(legacy.join("head")).unwrap(), "1");
}
