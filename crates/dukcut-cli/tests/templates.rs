//! The `templates` commands (`find`, `show`, `use`, `add`), run against a local
//! registry directory.

mod common;

use std::path::{Path, PathBuf};

use dukcut_core::sha256::Sha256;
use serde_json::{Value, json};

fn sha256(text: &str) -> String {
    let mut h = Sha256::default();
    h.update(text.as_bytes());
    h.hex()
}

fn registry_workspace(name: &str) -> (PathBuf, PathBuf) {
    let dir = common::workspace(name);
    let reg = dir.join("registry");
    std::fs::create_dir_all(reg.join("templates/talking-head")).unwrap();
    std::fs::create_dir_all(reg.join("templates/lower-third")).unwrap();
    std::fs::create_dir_all(reg.join("templates/intro-pop")).unwrap();
    std::fs::create_dir_all(reg.join("templates/outro-cta")).unwrap();

    let talking_head = json!({
        "$vars": {
            "title": {"description": "Episode title", "default": "My Episode"},
            "accent": {"description": "Brand accent hex", "default": "#22c55e"}
        },
        "version": 1,
        "output": {"width": 640, "height": 360, "fps": 30},
        "assets": {},
        "styles": {
            "heading": {"size": 0.08, "color": "#ffffff"}
        },
        "tracks": [
            {"id": "video", "kind": "video", "clips": [
                {"id": "bg", "shape": {"size": [1, 1], "color": "#111827"}, "start": 0, "duration": 6}
            ]},
            {"id": "titles", "kind": "video", "clips": [
                {"id": "ep_title", "text": {"content": "{{title}}", "style": "heading"}, "start": 0.5, "duration": 3}
            ]},
            {"id": "accent", "kind": "video", "clips": [
                {"id": "accent_bar", "shape": {"size": [0.4, 0.02], "color": "{{accent}}"}, "start": 0.5, "duration": 3}
            ]}
        ],
        "markers": [{"id": "hook", "at": 1.0, "note": "Hook moment"}]
    })
    .to_string();

    let lower_third = json!({
        "$vars": {
            "accent": {"description": "Bar color", "default": "#3b82f6"},
            "speaker": {"description": "Default speaker name", "default": "Ana Ruiz"}
        },
        "styles": {
            "lt_name": {"size": 0.05, "color": "#ffffff"}
        },
        "compositions": {
            "lower_third": {
                "params": {"name": "{{speaker}}"},
                "tracks": [
                    {"id": "lt_bar", "kind": "video", "clips": [
                        {"id": "bar", "shape": {"size": [0.02, 0.12], "color": "{{accent}}"}, "start": 0, "duration": 4}
                    ]},
                    {"id": "lt_text", "kind": "video", "clips": [
                        {"id": "name", "text": {"content": "${name}", "style": "lt_name"}, "start": 0, "duration": 4}
                    ]}
                ]
            }
        }
    })
    .to_string();

    let intro_pop = json!({
        "$vars": {
            "intro_text": {"default": "WELCOME"}
        },
        "tracks": [
            {"id": "video", "kind": "video", "clips": [
                {"id": "intro_bg", "shape": {"size": [1, 1], "color": "#09090b"}, "start": 0, "duration": 2},
            ]},
            {"id": "titles", "kind": "video", "clips": [
                {"id": "intro_heading", "text": {"content": "{{intro_text}}"}, "start": 0.2, "duration": 1.6}
            ]}
        ],
        "markers": [{"id": "intro_start", "at": 0.0}]
    })
    .to_string();

    let outro_cta = json!({
        "$vars": {
            "cta": {"default": "Subscribe"}
        },
        "tracks": [
            {"id": "video", "kind": "video", "clips": [
                {"id": "outro_bg", "shape": {"size": [1, 1], "color": "#0f172a"}, "start": 0, "duration": 3}
            ]},
            {"id": "titles", "kind": "video", "clips": [
                {"id": "outro_text", "text": {"content": "{{cta}}"}, "start": 0.3, "duration": 2.4}
            ]}
        ]
    })
    .to_string();

    std::fs::write(
        reg.join("templates/talking-head/template.json"),
        &talking_head,
    )
    .unwrap();
    std::fs::write(
        reg.join("templates/talking-head/README.md"),
        "# Talking Head\n\nReplace `bg` with your camera footage.\n",
    )
    .unwrap();
    std::fs::write(
        reg.join("templates/lower-third/template.json"),
        &lower_third,
    )
    .unwrap();
    std::fs::write(reg.join("templates/intro-pop/template.json"), &intro_pop).unwrap();
    std::fs::write(reg.join("templates/outro-cta/template.json"), &outro_cta).unwrap();

    let index = json!({
        "version": 1,
        "repository": "dukcut/templates",
        "templates": [
            {
                "id": "talking-head",
                "name": "YouTube Talking Head",
                "kind": "project",
                "summary": "16:9 talking-head starter with accent bar and title.",
                "description": "Designed for YouTube tutorials and commentary.",
                "tags": ["youtube", "talking-head", "tutorial"],
                "aspect": ["16:9"],
                "duration": 6.0,
                "pairs_with": ["lower-third", "outro-cta"],
                "provides": {"styles": ["heading"], "tracks": ["video", "titles"]},
                "variables": [
                    {"name": "title", "description": "Episode title", "default": "My Episode", "required": false},
                    {"name": "accent", "description": "Brand accent hex", "default": "#22c55e", "required": false}
                ],
                "author": "dukcut",
                "path": "templates/talking-head/template.json",
                "readme": "templates/talking-head/README.md",
                "sha256": sha256(&talking_head)
            },
            {
                "id": "lower-third",
                "name": "Clean Lower Third",
                "kind": "block",
                "summary": "Reusable lower third composition with accent bar.",
                "tags": ["lower-third", "interview", "minimal"],
                "aspect": ["16:9", "9:16"],
                "duration": 4.0,
                "pairs_with": ["talking-head"],
                "provides": {"compositions": ["lower_third"], "styles": ["lt_name"]},
                "variables": [
                    {"name": "accent", "description": "Bar color", "default": "#3b82f6", "required": false},
                    {"name": "speaker", "description": "Default speaker name", "default": "Ana Ruiz", "required": false}
                ],
                "author": "dukcut",
                "path": "templates/lower-third/template.json",
                "sha256": sha256(&lower_third)
            },
            {
                "id": "intro-pop",
                "name": "Pop Intro",
                "kind": "block",
                "summary": "Punchy 2-second intro bumper.",
                "tags": ["intro", "opener"],
                "aspect": ["16:9"],
                "duration": 2.0,
                "provides": {"tracks": ["video", "titles"]},
                "path": "templates/intro-pop/template.json",
                "sha256": sha256(&intro_pop)
            },
            {
                "id": "outro-cta",
                "name": "Outro Call to Action",
                "kind": "block",
                "summary": "3-second closing subscribe card.",
                "tags": ["outro", "cta", "youtube"],
                "aspect": ["16:9"],
                "duration": 3.0,
                "provides": {"tracks": ["video", "titles"]},
                "path": "templates/outro-cta/template.json",
                "sha256": sha256(&outro_cta)
            }
        ]
    });
    std::fs::write(reg.join("index.json"), index.to_string()).unwrap();
    (dir, reg)
}

fn run(dir: &Path, reg: &Path, args: &[&str]) -> (i32, Value) {
    let reg_str = reg.to_str().unwrap();
    let mut full = vec!["templates"];
    full.extend_from_slice(args);
    full.extend(["--registry", reg_str]);
    common::run(dir, &full)
}

#[test]
fn find_and_show_discover_and_inspect_templates() {
    let (dir, reg) = registry_workspace("templates-find-show");

    let (code, answer) = run(&dir, &reg, &["find", "lower", "third"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["total"], json!(4));
    assert_eq!(answer["templates"][0]["id"], json!("lower-third"));

    let (code, answer) = run(&dir, &reg, &["find", "--kind", "block", "--aspect", "9:16"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["templates"].as_array().unwrap().len(), 1);
    assert_eq!(answer["templates"][0]["id"], json!("lower-third"));

    let (code, answer) = run(&dir, &reg, &["show", "talking-head", "--raw"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["template"]["id"], json!("talking-head"));
    assert!(
        answer["template"]["readme"]
            .as_str()
            .unwrap()
            .contains("Replace `bg`")
    );
    assert_eq!(
        answer["template"]["pairs_with"],
        json!(["lower-third", "outro-cta"])
    );
    assert!(answer["raw"].is_object());

    // Unknown template gives exit 2 and closest matches in hint.
    let (code, answer) = run(&dir, &reg, &["show", "lower"]);
    assert_eq!(code, 2, "{answer}");
    assert_eq!(answer["issues"][0]["code"], json!("unknown_template"));
    assert!(
        answer["issues"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("lower-third")
    );
}

#[test]
fn use_combines_project_with_blocks_and_appends() {
    let (dir, reg) = registry_workspace("templates-use-combine");

    let (code, answer) = run(
        &dir,
        &reg,
        &[
            "use",
            "talking-head",
            "--with",
            "lower-third",
            "--append",
            "outro-cta",
            "--set",
            "title=Hello World",
            "--set",
            "accent=#ff5500",
            "--set",
            "speaker=Luis",
            "--set",
            "cta=Follow now",
            "-o",
            "combined.json",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        answer["templates"],
        json!(["talking-head", "lower-third", "outro-cta"])
    );
    // 6s talking-head + 3s outro-cta = 9s at 30fps = 270 frames
    assert_eq!(answer["projects"][0]["summary"]["frames"], json!(270));

    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("combined.json")).unwrap()).unwrap();
    // Shared variable `accent` flowed to BOTH talking-head and lower-third!
    assert_eq!(
        saved["compositions"]["lower_third"]["params"]["name"],
        json!("Luis")
    );
    assert_eq!(
        saved["compositions"]["lower_third"]["tracks"][0]["clips"][0]["shape"]["color"],
        json!("#ff5500")
    );
    assert_eq!(
        saved["tracks"][2]["clips"][0]["shape"]["color"],
        json!("#ff5500")
    );
    // Outro clip was appended cleanly at t=6s on the reused `video` track.
    assert_eq!(saved["tracks"][0]["clips"][1]["id"], json!("outro_bg"));
    assert_eq!(saved["tracks"][0]["clips"][1]["start"], json!(6.0));
}

#[test]
fn add_merges_blocks_ripples_intro_and_supports_undo() {
    let (dir, reg) = registry_workspace("templates-add-undo");

    // Create base project first
    let (code, answer) = run(&dir, &reg, &["use", "talking-head", "-o", "project.json"]);
    assert_eq!(code, 0, "{answer}");

    // Dry-run adding lower-third does not save
    let (code, answer) = run(
        &dir,
        &reg,
        &["add", "lower-third", "project.json", "--dry-run"],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["saved"], json!(false));
    assert_eq!(answer["added"]["compositions"], json!(["lower_third"]));

    // Real add lower-third
    let (code, answer) = run(&dir, &reg, &["add", "lower-third", "project.json"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["saved"], json!(true));
    assert_eq!(answer["added"]["compositions"], json!(["lower_third"]));
    assert_eq!(answer["added"]["styles"], json!(["lt_name"]));

    // Prepend intro at 0 with --ripple
    let (code, answer) = run(
        &dir,
        &reg,
        &["add", "intro-pop", "project.json", "--at", "0", "--ripple"],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["saved"], json!(true));
    // 2s intro + 6s talking-head = 8s = 240 frames
    assert_eq!(answer["summary"]["frames"], json!(240));

    // Undo reverts the intro cleanly
    let (code, answer) = common::run(&dir, &["undo", "project.json"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["moved"], json!(true));

    let after_undo: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    assert_eq!(
        after_undo["tracks"][0]["clips"].as_array().unwrap().len(),
        1
    );
    assert_eq!(after_undo["tracks"][0]["clips"][0]["start"], json!(0.0));
}
