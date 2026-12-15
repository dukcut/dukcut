//! Drive the real stdio transport without registering an MCP server.
mod common;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use common::{TestDir, ok};
use serde_json::{Value, json};

const PROJECT: &str = "videos/main/project.json";

fn call(name: &str, args: Value) -> Value {
    json!({"method":"tools/call","params":{"name":name,"arguments":args}})
}

fn session(dir: &Path, edits: bool, requests: Vec<Value>) -> Vec<Value> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dukcut"));
    cmd.current_dir(dir)
        .env("DUKCUT_LOG", "off")
        .args(["mcp", PROJECT]);
    if edits {
        cmd.arg("--allow-edits");
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", json!({"jsonrpc":"2.0","id":"hello","method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}})).unwrap();
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    let count = requests.len();
    for (i, mut req) in requests.into_iter().enumerate() {
        req["jsonrpc"] = json!("2.0");
        req["id"] = json!(i);
        writeln!(input, "{req}").unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let mut answers: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(answers.len(), count + 1);
    let init = answers.remove(0);
    assert_eq!(init["id"], "hello");
    assert_eq!(init["result"]["capabilities"], json!({"tools":{}}));
    for (i, reply) in answers.iter().enumerate() {
        assert_eq!(reply["id"], i);
        assert_eq!(reply["jsonrpc"], "2.0");
    }
    answers
}

fn payload(answer: &Value) -> Value {
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.len() <= 12 * 1024);
    serde_json::from_str(text).unwrap()
}

#[test]
fn compact_read_only_catalog_and_on_demand_schemas() {
    let dir = TestDir::new("mcp-read");
    ok(&dir, &["init"]);
    let before = ok(&dir, &["context", PROJECT]);
    let replies = session(
        &dir,
        false,
        vec![
            json!({"method":"tools/list"}),
            call("dukcut_context", json!({})),
            call("dukcut_capabilities", json!({})),
            call("dukcut_schema", json!({"kind":"section","name":"text"})),
            call(
                "dukcut_schema",
                json!({"kind":"section","name":"text","pointer":"/properties/content"}),
            ),
            call("dukcut_edit", json!({"apply":true})),
            call("dukcut_context", json!({"project":"other.json"})),
            json!({"method":"ping"}),
        ],
    );
    let tools = &replies[0]["result"]["tools"];
    assert_eq!(tools.as_array().unwrap().len(), 3);
    assert!(tools.to_string().len() < 2048);
    assert_eq!(payload(&replies[1]), before);
    assert_eq!(payload(&replies[2]), ok(&dir, &["capabilities"]));
    assert_eq!(replies[3]["result"]["isError"], true);
    assert_eq!(payload(&replies[4])["type"], "string");
    assert_eq!(replies[5]["error"]["code"], -32602);
    assert_eq!(replies[6]["result"]["isError"], true);
    assert_eq!(replies[7]["result"], json!({}));
    assert_eq!(ok(&dir, &["context", PROJECT]), before);
}

#[test]
fn preview_commit_replay_and_reject_a_stale_edit() {
    let dir = TestDir::new("mcp-write");
    ok(&dir, &["init"]);
    let before = ok(&dir, &["context", PROJECT]);
    let mut edit = json!({"revision":before["revision"],"key":"shorten",
        "ops":[{"op":"trim","clip":"placeholder","tail":0.5}]});
    let preview = call("dukcut_edit", edit.clone());
    edit["apply"] = json!(true);
    let commit = call("dukcut_edit", edit.clone());
    edit["key"] = json!("another");
    let replies = session(
        &dir,
        true,
        vec![
            json!({"method":"tools/list"}),
            preview,
            call("dukcut_context", json!({})),
            commit.clone(),
            commit,
            call("dukcut_edit", edit),
        ],
    );
    let tools = &replies[0]["result"]["tools"];
    assert_eq!(tools.as_array().unwrap().len(), 4);
    assert!(tools.to_string().len() < 2048);
    assert_eq!(payload(&replies[1])["saved"], false);
    assert_eq!(payload(&replies[2]), before);
    assert_eq!(payload(&replies[3])["saved"], true);
    assert_eq!(payload(&replies[4])["replayed"], true);
    assert_eq!(replies[5]["result"]["isError"], true);
    assert_eq!(
        payload(&replies[5])["issues"][0]["code"],
        "revision_conflict"
    );
    assert_eq!(ok(&dir, &["context", PROJECT])["duration"], 2.5);
}

#[test]
fn global_flags_cannot_mix_cli_events_into_mcp() {
    let dir = TestDir::new("mcp-flags");
    ok(&dir, &["init"]);
    for args in [
        ["--progress", "mcp", PROJECT],
        ["mcp", PROJECT, "--progress"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_dukcut"))
            .current_dir(&dir)
            .env("DUKCUT_LOG", "off")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn preview_never_publishes_analysis_beside_shared_media() {
    let dir = TestDir::new("mcp-preview-cache");
    ok(&dir, &["init"]);
    let samples: Vec<i16> = (0..4 * 48000)
        .map(|i| {
            if (48000..144000).contains(&i) {
                0
            } else {
                ((i as f64 * 0.1).sin() * 16000.0) as i16
            }
        })
        .collect();
    common::write_wav(&dir.join("shared.wav"), 48000, 1, &samples);
    let project = json!({"version":1,"output":{"width":320,"height":180,"fps":20},
        "assets":{"talk":{"path":"../../shared.wav"}},
        "tracks":[{"id":"a","kind":"audio","clips":[{"id":"talk","asset":"talk","start":0,"duration":4}]}]});
    std::fs::write(dir.join(PROJECT), project.to_string()).unwrap();
    let before = ok(&dir, &["context", PROJECT]);
    let mut args =
        json!({"revision":before["revision"],"key":"pause","ops":[{"op":"cut_silences"}]});
    let preview = call("dukcut_edit", args.clone());
    args["ops"]
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"remove_clip","clip":"missing"}));
    let replies = session(&dir, true, vec![preview, call("dukcut_edit", args)]);
    assert_eq!(payload(&replies[0])["saved"], false);
    assert!(
        payload(&replies[0])["summary"]["duration"]
            .as_f64()
            .unwrap()
            < 3.0
    );
    assert_eq!(replies[1]["result"]["isError"], true);
    assert_eq!(ok(&dir, &["context", PROJECT]), before);
    assert!(!dir.join(".dukcut").exists());
}
