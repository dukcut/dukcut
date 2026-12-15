mod common;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use common::{TestDir, ok};
use serde_json::{Value, json};

const PROJECT: &str = "videos/main/project.json";

fn context(dir: &Path) -> Value {
    ok(dir, &["context", PROJECT])
}

fn revision(context: &Value) -> &str {
    context["revision"].as_str().unwrap()
}

fn edit(dir: &Path, ops: &Value, revision: &str, key: &str, flags: &[&str]) -> (i32, Value) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .env("DUKCUT_LOG", "off")
        .args([
            "--json",
            "edit",
            PROJECT,
            "-",
            "--if-revision",
            revision,
            "--idempotency-key",
            key,
        ])
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(ops.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let answer = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!("edit did not return JSON: {err}, {output:?}");
    });
    (output.status.code().unwrap(), answer)
}

fn rough_cut(dir: &Path) -> Value {
    ok(dir, &["init"]);
    let starter = context(dir);
    let track = &starter["clips"][0]["track"];
    let placeholder = &starter["clips"][0]["id"];
    let ops = json!([
        {"op":"set_output","fields":{"width":160,"height":90,"fps":24}},
        {"op":"remove_clip","clip":placeholder},
        {"op":"add_clip","track":track,"clip":{
            "id":"opener","start":0,"duration":1,"shape":{"size":[1,1],"color":"#0080ff"}
        }},
        {"op":"add_clip","track":track,"clip":{
            "id":"end-card","start":1.25,"duration":1,"shape":{"size":[1,1],"color":"#ffa000"}
        }}
    ]);
    let (status, answer) = edit(dir, &ops, revision(&starter), "rough-cut", &[]);
    assert_eq!(status, 0, "{answer}");
    let rough = context(dir);
    assert_eq!(revision(&rough), revision(&answer));
    rough
}

#[test]
fn editor_closes_a_reported_gap_and_verifies_the_deliverable() {
    let dir = TestDir::new("agent-editor");
    let rough = rough_cut(&dir);
    let schema = ok(&dir, &["schema", "--op", "cut"]);
    let required = schema["required"].as_array().unwrap();
    assert!(required.contains(&json!("start")) && required.contains(&json!("end")));

    let check = ["check", PROJECT, "--only", "gap", "--no-audio"];
    let report = ok(&dir, &check);
    let gap = &report["findings"][0];
    assert_eq!(gap["code"], "gap");
    assert_eq!(gap["start"], 1.0);
    assert_eq!(gap["end"], 1.25);
    let repair = json!([
        {"op":"cut","start":gap["start"],"end":gap["end"]},
        {"op":"add_marker","id":"handoff","at":gap["start"],"note":"Cut directly to the end card"}
    ]);
    let (status, dry) = edit(&dir, &repair, revision(&rough), "close-gap", &["--dry-run"]);
    assert_eq!(status, 0, "{dry}");
    assert_eq!(dry["saved"], false);
    assert_eq!(context(&dir), rough);
    assert_eq!(ok(&dir, &check)["findings"], report["findings"]);

    let (status, saved) = edit(&dir, &repair, revision(&rough), "close-gap", &[]);
    assert_eq!(status, 0, "{saved}");
    assert_eq!(saved["saved"], true);
    assert_ne!(revision(&saved), revision(&rough));
    assert_eq!(ok(&dir, &check)["findings"], json!([]));

    let still = "videos/main/out/handoff.png";
    let frame = ok(&dir, &["frame", PROJECT, "--at", "@handoff", "-o", still]);
    assert_eq!(frame["output"], still);
    assert_eq!(ok(&dir, &["probe", still])["video"]["width"], 160);

    let preview = "videos/main/out/review.mp4";
    let draft = ok(&dir, &["render", PROJECT, "--preview", "-o", preview]);
    assert_eq!(draft["frames"], 48);
    assert_eq!(ok(&dir, &["probe", preview])["video"]["width"], 80);

    let deliverable = "videos/main/out/final.mp4";
    ok(&dir, &["render", PROJECT, "-o", deliverable]);
    let verified = ok(&dir, &["probe", deliverable]);
    assert_eq!(verified["duration"], 2.0);
    assert_eq!(verified["video"]["width"], 160);
    assert_eq!(verified["video"]["height"], 90);
}

#[test]
fn stale_editor_replans_from_the_first_editors_handoff() {
    let dir = TestDir::new("agent-handoff");
    let first = rough_cut(&dir);
    let second = context(&dir);
    assert_eq!(revision(&first), revision(&second));

    let align = json!([
        {"op":"move_clip","clip":"end-card","start":1},
        {"op":"add_marker","id":"end_card_start","at":1,"note":"Keep the start fixed when shortening"}
    ]);
    let target_duration = 1.75;
    let old_trim = json!({"op":"trim","clip":"end-card",
        "tail":second["duration"].as_f64().unwrap() - target_duration});

    let (status, aligned) = edit(&dir, &align, revision(&first), "align-card", &[]);
    assert_eq!(status, 0, "{aligned}");
    let (status, conflict) = edit(&dir, &old_trim, revision(&second), "fit-runtime", &[]);
    assert_eq!(status, 2, "{conflict}");
    assert_eq!(conflict["issues"][0]["code"], "revision_conflict");
    let handoff = context(&dir);
    assert_eq!(revision(&handoff), revision(&aligned));

    let (status, replayed) = edit(&dir, &align, revision(&first), "align-card", &[]);
    assert_eq!(status, 0, "{replayed}");
    assert_eq!(replayed["replayed"], true);
    assert_eq!(context(&dir), handoff);
    assert_eq!(
        handoff["decisions"],
        json!(["@end_card_start: Keep the start fixed when shortening"])
    );

    let replan = json!([
        {"op":"trim","clip":"end-card","tail":handoff["duration"].as_f64().unwrap() - target_duration},
        {"op":"set","clip":"end-card","fields":{"note":"Shortened the tail to fit the runtime"}}
    ]);
    let (status, fitted) = edit(&dir, &replan, revision(&handoff), "fit-runtime", &[]);
    assert_eq!(status, 0, "{fitted}");
    let finished = context(&dir);
    assert_eq!(revision(&finished), revision(&fitted));
    assert_eq!(finished["duration"], target_duration);
    assert_eq!(finished["clips"][1]["id"], "end-card");
    assert_eq!(finished["clips"][1]["start"], 1.0);
    assert_eq!(finished["clips"][1]["duration"], 0.75);
    assert_eq!(
        finished["decisions"],
        json!([
            "@end_card_start: Keep the start fixed when shortening",
            "clip end-card: Shortened the tail to fit the runtime"
        ])
    );
}
