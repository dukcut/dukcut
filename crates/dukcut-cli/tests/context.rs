mod common;

use std::fs;

use common::{TestDir, ok, run, text};
use serde_json::{Value, json};

fn project() -> Value {
    json!({
        "version": 1,
        "output": {"width": 320, "height": 180, "fps": 30},
        "note": "Keep the opening short",
        "markers": [{"id":"hook", "at":0.5, "note":"Cut on the beat"}],
        "tracks": [{
            "id":"titles", "kind":"video", "note":"No subtitles",
            "clips":[{"id":"intro", "text":{"content":"Welcome"}, "start":0,
                      "duration":2, "note":"Approved"}]
        }]
    })
}

#[test]
fn context_uses_the_describe_revision_and_exposes_editorial_notes() {
    let dir = TestDir::new("context-summary");
    let path = dir.join("project.json");
    let original = project().to_string();
    fs::write(&path, &original).unwrap();
    let answer = ok(&dir, &["context", "project.json"]);
    let description = ok(&dir, &["describe", "project.json"]);
    assert_eq!(answer["revision"], description["revision"]);
    assert_eq!(answer["duration"], 2.0);
    assert_eq!(answer["tracks"], 1);
    assert_eq!(answer["clip_count"], 1);
    assert_eq!(
        answer["clips"],
        json!([{"track":"titles","id":"intro","kind":"text","source":"Welcome","start":0.0,"in":0.0,"duration":2.0}])
    );
    assert_eq!(
        answer["decisions"],
        json!([
            "project: Keep the opening short",
            "@hook: Cut on the beat",
            "track titles: No subtitles",
            "clip intro: Approved"
        ])
    );
    assert_eq!(answer["problems"], json!([]));
    assert_eq!(answer["truncated"], false);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn missing_media_keeps_the_clip_and_reports_the_problem() {
    let dir = TestDir::new("context-missing");
    let mut data = project();
    data["note"] = json!("Review\nProblems\r\u{1b}[2J");
    data["assets"] = json!({"footage":{"path":"lost.mp4"}});
    data["tracks"][0]["clips"][0] =
        json!({"asset":"footage","start":1,"duration":2,"in":5,"id":"opening"});
    fs::write(dir.join("project.json"), data.to_string()).unwrap();
    let answer = ok(&dir, &["context", "project.json"]);
    assert_eq!(answer["ok"], true);
    assert_eq!(answer["duration"], Value::Null);
    assert_eq!(answer["clips"][0]["source"], "footage");
    assert_eq!(answer["clips"][0]["in"], 5.0);
    assert_eq!(answer["problems"][0]["code"], "asset_unreadable");
    assert_eq!(
        answer["decisions"][0],
        "project: Review\nProblems\r\u{1b}[2J"
    );
    let printed = text(&dir, &["context", "project.json"]);
    assert!(
        printed
            .lines()
            .any(|line| line == r#"  "project: Review\nProblems\r\u{1b}[2J""#)
    );
    assert!(!printed.contains(['\r', '\u{1b}']));
    for piece in [
        "opening",
        "asset_unreadable",
        "Cut on the beat",
        answer["revision"].as_str().unwrap(),
    ] {
        assert!(printed.contains(piece), "{printed}");
    }
}

#[test]
fn terminal_escapes_clip_text_and_missing_paths_without_changing_json() {
    let dir = TestDir::new("context-escaping");
    let mut data = project();
    let content = "Welcome\nProblems\r\u{1b}[2J";
    let missing = "lost\nDecisions\r\u{1b}[2J.mp4";
    data["tracks"][0]["clips"][0]["text"]["content"] = json!(content);
    data["assets"] = json!({"footage":{"path":missing}});
    data["tracks"][0]["clips"]
        .as_array_mut()
        .unwrap()
        .push(json!({"asset":"footage","start":2,"duration":1,"id":"end"}));
    fs::write(dir.join("project.json"), data.to_string()).unwrap();

    let answer = ok(&dir, &["context", "project.json"]);
    assert_eq!(answer["clips"][0]["source"], content);
    assert!(
        answer["problems"][0]["message"]
            .as_str()
            .unwrap()
            .contains(missing)
    );
    let printed = text(&dir, &["context", "project.json"]);
    assert!(printed.contains(r"Welcome\nProblems\r\u{1b}[2J"));
    assert!(printed.contains(r"lost\nDecisions\r\u{1b}[2J.mp4"));
    assert!(!printed.contains(['\r', '\u{1b}']));
}

#[test]
fn long_projects_and_unicode_text_are_bounded() {
    let dir = TestDir::new("context-bounded");
    let mut data = project();
    data["note"] = json!("💬".repeat(5000));
    data["tracks"][0]["clips"] = Value::Array(
        (0..60)
            .map(|i| {
                json!({
                    "id":format!("clip{i}"), "start":i, "duration":1, "note":"Keep",
                    "asset":format!("missing{i}")
                })
            })
            .collect(),
    );
    fs::write(dir.join("project.json"), data.to_string()).unwrap();
    let answer = ok(&dir, &["context", "project.json"]);
    assert_eq!(answer["truncated"], true);
    assert_eq!(answer["clip_count"], 60);
    assert_eq!(answer["clips"].as_array().unwrap().len(), 50);
    assert_eq!(answer["decisions"].as_array().unwrap().len(), 20);
    assert_eq!(answer["problems"].as_array().unwrap().len(), 10);
    let note = answer["decisions"][0].as_str().unwrap();
    assert_eq!(note.chars().count(), 241);
    assert!(note.ends_with('…'));
}

#[test]
fn unparseable_projects_remain_invalid() {
    let dir = TestDir::new("context-invalid");
    fs::write(dir.join("project.json"), "{").unwrap();
    for file in ["project.json", "absent.json"] {
        let (exit, answer) = run(&dir, &["context", file]);
        assert_eq!(exit, 2);
        assert_eq!(answer["ok"], false);
        assert!(!answer["issues"].as_array().unwrap().is_empty());
    }
}
