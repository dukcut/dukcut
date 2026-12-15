//! `dukcut options` and `dukcut choose` end to end: a round of options
//! written as pictures, clips, a page and a record, and one of them
//! applied to the project and marked.

mod common;

use std::fs;
use std::path::Path;

use common::{TestDir, ok, run};
use serde_json::Value;

const YELLOW: &str =
    r##"Yellow={"op":"set","clip":"placeholder","fields":{"text.color":"#ffd400"}}"##;

/// A project of one title, as `init` lays it out.
fn project(name: &str) -> TestDir {
    let dir = TestDir::new(name);
    ok(&dir, &["init"]);
    dir
}

fn record(dir: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(dir.join("options.json")).unwrap()).unwrap()
}

#[test]
fn shows_a_frame_of_each_option_and_applies_the_one_chosen() {
    let dir = project("options_frame");
    let video = "videos/main/project.json";
    let before = fs::read_to_string(dir.join(video)).unwrap();
    let answer = ok(
        &dir,
        &[
            "options",
            video,
            "-o",
            "references/color",
            "--at",
            "1",
            "--title",
            "Color <1>",
            "--try",
            "As it is=[]",
            "--try",
            YELLOW,
        ],
    );
    let round = dir.join("references/color");
    for file in ["a.png", "b.png", "sheet.png", "index.html", "options.json"] {
        assert!(round.join(file).is_file(), "{file}");
    }
    assert_eq!(answer["options"][1]["id"], "b");
    assert_eq!(answer["options"][1]["label"], "Yellow");
    assert!(answer["options"][1].get("video").is_none());
    // The options differ, and showing them changed nothing.
    assert_ne!(
        fs::read(round.join("a.png")).unwrap(),
        fs::read(round.join("b.png")).unwrap()
    );
    assert_eq!(fs::read_to_string(dir.join(video)).unwrap(), before);
    let kept = record(&round);
    assert_eq!(kept["chosen"], Value::Null);
    assert_eq!(kept["options"][1]["ops"][0]["op"], "set");
    let page = fs::read_to_string(round.join("index.html")).unwrap();
    assert!(page.contains("<h1>Color &lt;1&gt;</h1>"));
    assert!(page.contains("src=\"b.png\"") && !page.contains("class=\"chosen\""));

    // A dry run says what would change and marks nothing.
    let dry = ok(
        &dir,
        &["choose", video, "references/color", "yellow", "--dry-run"],
    );
    assert_eq!(dry["saved"], false);
    assert_eq!(record(&round)["chosen"], Value::Null);

    // By label or by letter, whatever the case.
    let chosen = ok(&dir, &["choose", video, "references/color", "B"]);
    assert_eq!(chosen["saved"], true);
    assert!(
        fs::read_to_string(dir.join(video))
            .unwrap()
            .contains("#ffd400")
    );
    assert_eq!(record(&round)["chosen"], "b");
    let page = fs::read_to_string(round.join("index.html")).unwrap();
    assert_eq!(page.matches("class=\"chosen\"").count(), 1);
    // The choice is one edit, which `undo` takes back.
    ok(&dir, &["undo", video]);
    assert_eq!(fs::read_to_string(dir.join(video)).unwrap(), before);
}

#[test]
fn a_failed_page_write_reports_the_saved_choice_once() {
    let dir = project("choose_page_error");
    let video = "videos/main/project.json";
    fs::create_dir(dir.join("index.html")).unwrap();
    fs::write(
        dir.join("options.json"),
        r#"{"options":[{"id":"a","label":"Shorter",
        "ops":[{"op":"trim","clip":"placeholder","tail":0.5}],"image":"a.png"}]}"#,
    )
    .unwrap();
    let answer = ok(&dir, &["choose", video, ".", "a"]);
    assert_eq!(answer["saved"], true);
    assert_eq!(answer["summary"]["duration"], 2.5);
    assert!(answer["notes"][0].as_str().unwrap().contains("index.html"));
    assert_eq!(answer["recorded"], false);
    let saved = fs::read(dir.join(video)).unwrap();
    fs::remove_dir(dir.join("index.html")).unwrap();
    let repaired = ok(&dir, &["choose", video, ".", "a", "--record-only"]);
    assert_eq!(repaired["recorded"], true);
    assert_eq!(fs::read(dir.join(video)).unwrap(), saved);
    assert_eq!(record(&dir)["chosen"], "a");
    assert!(
        fs::read_to_string(dir.join("index.html"))
            .unwrap()
            .contains("class=\"chosen\"")
    );
}

#[test]
fn shows_a_stretch_of_each_option_as_a_clip() {
    let dir = project("options_range");
    let video = "videos/main/project.json";
    let answer = ok(
        &dir,
        &[
            "options",
            video,
            "-o",
            "round",
            "--range",
            "0:1",
            "--scale",
            "0.25",
            "--try",
            "Cut=[]",
            "--try",
            r#"Fade={"op":"set","clip":"placeholder","fields":{"fade_in":1}}"#,
        ],
    );
    assert_eq!(answer["options"][1]["video"], "round/b.mp4");
    let probed = ok(&dir, &["probe", "round/b.mp4"]);
    assert_eq!(probed["duration"], 1.0);
    let picture = &probed["video"];
    assert_eq!(
        (&picture["width"], &picture["height"]),
        (&480.into(), &270.into())
    );
    let page = fs::read_to_string(dir.join("round/index.html")).unwrap();
    assert!(page.contains("<video src=\"b.mp4\" poster=\"b.png\""));
    assert_eq!(record(&dir.join("round"))["options"][1]["video"], "b.mp4");
}

#[test]
fn refuses_a_bad_option_before_writing_anything() {
    let dir = project("options_refused");
    let video = "videos/main/project.json";
    let tried = |option: &str| {
        let (code, answer) = run(
            &dir,
            &[
                "options",
                video,
                "-o",
                "round",
                "--at",
                "1",
                "--try",
                "As it is=[]",
                "--try",
                option,
            ],
        );
        assert_eq!(code, 2, "{option}: {answer}");
        answer["issues"][0]["code"].as_str().unwrap().to_string()
    };
    assert_eq!(tried("no label"), "invalid_argument");
    assert_eq!(tried("As it is=[]"), "invalid_argument");
    assert_eq!(tried(r#"X={"op":"nope"}"#), "invalid_ops");
    assert_eq!(
        tried(r#"X={"op":"remove_clip","clip":"nope"}"#),
        "edit_failed"
    );
    assert!(!dir.join("round").exists());

    ok(
        &dir,
        &[
            "options", video, "-o", "round", "--at", "1", "--try", YELLOW,
        ],
    );
    let (code, answer) = run(&dir, &["choose", video, "round", "c"]);
    assert_eq!(code, 2, "{answer}");
    assert!(
        answer["issues"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("a (Yellow)")
    );
}

#[test]
fn repair_requires_the_same_project_choice_and_round() {
    let dir = project("choose-identity");
    let video = "videos/main/project.json";
    let generate = [
        "options",
        video,
        "-o",
        "round",
        "--at",
        "1",
        "--try",
        "Original=[]",
        "--try",
        YELLOW,
    ];
    let repair = ["choose", video, "round", "b", "--record-only"];
    ok(&dir, &generate);
    ok(&dir, &["choose", video, "round", "b"]);
    fs::copy(dir.join(video), dir.join("other.json")).unwrap();
    assert_eq!(
        run(
            &dir,
            &["choose", "other.json", "round", "b", "--record-only"]
        )
        .0,
        2
    );
    assert_eq!(
        run(&dir, &["choose", video, "round", "a", "--record-only"]).0,
        2
    );
    ok(&dir, &repair);
    ok(&dir, &generate);
    let before = fs::read(dir.join("round/index.html")).unwrap();
    assert_eq!(run(&dir, &repair).0, 2);
    assert!(record(&dir.join("round"))["chosen"].is_null());
    assert_eq!(fs::read(dir.join("round/index.html")).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn round_publications_preserve_private_modes() {
    use std::os::unix::fs::PermissionsExt;
    let dir = project("options-private");
    let video = "videos/main/project.json";
    let generate = [
        "options",
        video,
        "-o",
        "round",
        "--at",
        "1",
        "--try",
        "Original=[]",
        "--try",
        YELLOW,
    ];
    ok(&dir, &generate);
    let files = ["round/options.json", "round/index.html"].map(|path| dir.join(path));
    for path in &files {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    for command in [
        &generate[..],
        &["choose", video, "round", "b"],
        &["choose", video, "round", "b", "--record-only"],
    ] {
        ok(&dir, command);
        for path in &files {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}

#[test]
fn repair_cannot_supersede_another_projects_selection() {
    let dir = project("choose-superseded");
    let video = "videos/main/project.json";
    fs::copy(dir.join(video), dir.join("other.json")).unwrap();
    ok(
        &dir,
        &[
            "options",
            video,
            "-o",
            "round",
            "--at",
            "1",
            "--try",
            "Original=[]",
            "--try",
            YELLOW,
        ],
    );
    let page = dir.join("round/index.html");
    fs::remove_file(&page).unwrap();
    fs::create_dir(&page).unwrap();
    assert_eq!(
        ok(&dir, &["choose", video, "round", "b"])["recorded"],
        false
    );
    fs::remove_dir(&page).unwrap();
    ok(&dir, &["choose", "other.json", "round", "a"]);
    let before = fs::read(&page).unwrap();
    assert_eq!(
        run(&dir, &["choose", video, "round", "b", "--record-only"]).0,
        2
    );
    assert_eq!(record(&dir.join("round"))["chosen"], "a");
    assert_eq!(fs::read(page).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn round_publications_require_write_access_to_existing_files() {
    use std::os::unix::fs::PermissionsExt;
    let dir = project("choose-write-access");
    let video = "videos/main/project.json";
    let generate = [
        "options",
        video,
        "-o",
        "round",
        "--at",
        "1",
        "--try",
        "Original=[]",
        "--try",
        YELLOW,
    ];
    ok(&dir, &generate);
    let repair = ["choose", video, "round", "b", "--record-only"];
    for name in ["round/options.json", "round/index.html"] {
        let path = dir.join(name);
        let before = fs::read(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let choice = ok(&dir, &["choose", video, "round", "b"]);
        assert_eq!(choice["recorded"], false);
        assert_ne!(run(&dir, &repair).0, 0);
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        ok(&dir, &repair);
        assert_eq!(record(&dir.join("round"))["chosen"], "b");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        assert_ne!(run(&dir, &generate).0, 0);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        ok(&dir, &generate);
    }
}

#[test]
fn recreating_a_project_does_not_inherit_receipts() {
    let dir = project("choose-recreated");
    let video = "videos/main/project.json";
    let edit = [
        "edit",
        video,
        r#"{"op":"trim","clip":"placeholder","tail":0.5}"#,
        "--idempotency-key",
        "trim",
    ];
    ok(&dir, &edit);
    fs::write(
        dir.join("options.json"),
        r#"{"options":[{"id":"a","label":"Keep","ops":[],"image":"a.png"}]}"#,
    )
    .unwrap();
    ok(&dir, &["choose", video, ".", "a"]);
    fs::remove_file(dir.join(video)).unwrap();
    ok(&dir, &["init", "--video", "main"]);
    assert_eq!(
        run(&dir, &["choose", video, ".", "a", "--record-only"]).0,
        2
    );
    let result = ok(&dir, &edit);
    assert_eq!(result["replayed"], false);
    assert_eq!(result["summary"]["duration"], 2.5);
}

#[test]
fn interrupted_regeneration_invalidates_the_previous_choice() {
    let dir = project("choose-interrupted");
    let video = "videos/main/project.json";
    let generate = [
        "options",
        video,
        "-o",
        "round",
        "--at",
        "1",
        "--try",
        "Original=[]",
        "--try",
        YELLOW,
    ];
    ok(&dir, &generate);
    ok(&dir, &["choose", video, "round", "b"]);
    let page = fs::read(dir.join("round/index.html")).unwrap();
    let image = fs::read(dir.join("round/a.png")).unwrap();
    let sheet = dir.join("round/sheet.png");
    fs::remove_file(&sheet).unwrap();
    fs::create_dir(&sheet).unwrap();
    assert_ne!(run(&dir, &generate).0, 0);
    assert_ne!(fs::read(dir.join("round/a.png")).unwrap(), image);
    assert_eq!(
        run(&dir, &["choose", video, "round", "b", "--record-only"]).0,
        2
    );
    assert_eq!(fs::read(dir.join("round/index.html")).unwrap(), page);
    fs::remove_dir(sheet).unwrap();
    ok(&dir, &generate);
    ok(&dir, &["choose", video, "round", "a"]);
}
