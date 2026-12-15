//! `dukcut init` end to end: the layout it makes, that running it again
//! replaces nothing, and adding a video.

mod common;
#[path = "files/fetch_relink.rs"]
mod fetch_relink;
#[path = "files/transactions.rs"]
mod transactions;

use std::fs;

use common::{ok, run, workspace};
use serde_json::Value;

/// Each file's path under the project, and its status.
fn files(answer: &Value) -> Vec<(String, String)> {
    let root = answer["path"].as_str().unwrap();
    answer["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let path = file["path"].as_str().unwrap();
            let path = path.strip_prefix(root).unwrap().trim_start_matches('/');
            (path.to_string(), file["status"].as_str().unwrap().into())
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn lays_out_a_project_with_a_first_video() {
    let dir = workspace("init_first");
    let answer = ok(&dir, &["init", "show"]);
    assert_eq!(answer["video"], "main");
    assert_eq!(
        files(&answer),
        pairs(&[
            ("AGENTS.md", "created"),
            ("STYLE.md", "created"),
            (".gitignore", "created"),
            ("videos/main/project.json", "created"),
            ("videos/main/NOTES.md", "created"),
        ])
    );
    let root = dir.join("show");
    for made in [
        "media",
        "references",
        "videos/main/media",
        "videos/main/out",
    ] {
        assert!(root.join(made).is_dir(), "{made}");
    }
    assert!(
        answer["prompt"]
            .as_str()
            .unwrap()
            .contains("set this project up")
    );
    let notes = fs::read_to_string(root.join("videos/main/NOTES.md")).unwrap();
    assert!(notes.starts_with("# main\n"));
    let agents = fs::read_to_string(root.join("AGENTS.md")).unwrap();
    assert!(agents.contains("Where to save renders"));
    assert!(agents.contains("renders/"));
    let style = fs::read_to_string(root.join("STYLE.md")).unwrap();
    assert!(style.contains("where renders are saved"));
    let gitignore = fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(gitignore.contains("/renders/"));
    // The starting project is one dukcut takes.
    ok(&dir, &["validate", "show/videos/main/project.json"]);
}

#[test]
fn keeps_what_is_there_and_adds_videos() {
    let dir = workspace("init_again");
    ok(&dir, &["init"]);
    // The agent's first session: the style is written down.
    fs::write(dir.join("STYLE.md"), "# Style\n\n- No dissolves.\n").unwrap();

    // Again: nothing replaced, and no second video unasked.
    let again = ok(&dir, &["init"]);
    assert!(again.get("video").is_none());
    assert!(files(&again).iter().all(|(_, status)| status == "kept"));
    assert_eq!(
        fs::read_to_string(dir.join("STYLE.md")).unwrap(),
        "# Style\n\n- No dissolves.\n"
    );

    let added = ok(&dir, &["init", "--video", "episode-2"]);
    assert_eq!(added["video"], "episode-2");
    assert_eq!(
        files(&added),
        pairs(&[
            ("AGENTS.md", "kept"),
            ("STYLE.md", "kept"),
            (".gitignore", "kept"),
            ("videos/episode-2/project.json", "created"),
            ("videos/episode-2/NOTES.md", "created"),
        ])
    );
    assert!(
        added["prompt"]
            .as_str()
            .unwrap()
            .contains("videos/episode-2/NOTES.md")
    );
    assert!(dir.join("videos/main/project.json").is_file());
}

#[test]
fn refuses_a_video_name_that_is_a_path() {
    let dir = workspace("init_bad_name");
    let (code, answer) = run(&dir, &["init", "--video", "../elsewhere"]);
    assert_eq!(code, 2);
    assert_eq!(answer["issues"][0]["code"], "invalid_argument");
    assert!(!dir.join("AGENTS.md").exists());
}
