//! Markers and notes end to end, run as a caller would run them: added by
//! edits, listed, used as times by every command that takes one, carried
//! through cuts and undo, and never changing what is rendered.

use std::path::{Path, PathBuf};
use std::process::Command;

use dukcut_core::FrameRate;
use dukcut_media::{EncodeOptions, Writer};
use serde_json::{Value, json};

fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `dukcut --json …` in `dir` and returns its exit code and answer.
fn run(dir: &Path, arguments: &[&str]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .arg("--json")
        .args(arguments)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (
        output.status.code().unwrap(),
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("not JSON: {text}")),
    )
}

/// Like [`run`], for a command that must succeed.
fn ok(dir: &Path, arguments: &[&str]) -> Value {
    let (code, answer) = run(dir, arguments);
    assert_eq!(code, 0, "{arguments:?}: {answer}");
    answer
}

/// Runs `dukcut …` in `dir` and returns what it printed.
fn text(dir: &Path, arguments: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Red for 4 s, blue for 4 s, green for 4 s.
const COLORS: &str = r##"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
    "tracks": [{"id": "v", "kind": "video", "clips": [
        {"id": "red", "shape": {"size": [1, 1], "color": "#ff0000"}, "start": 0, "duration": 4},
        {"id": "blue", "shape": {"size": [1, 1], "color": "#0000ff"}, "start": 4, "duration": 4},
        {"id": "green", "shape": {"size": [1, 1], "color": "#00ff00"}, "start": 8, "duration": 4}]}]}"##;

const MARK: &str = r#"[{"op": "add_marker", "id": "hook_end", "at": 4.2, "note": "hook ends"},
    {"op": "add_marker", "id": "b_roll", "at": 5, "duration": 2, "note": "needs b-roll"},
    {"op": "add_marker", "id": "wink", "clip": "red", "at": 1.5},
    {"op": "add_marker", "id": "outro", "at": 8},
    {"op": "set_project", "fields": {"note": "rough cut for the client"}},
    {"op": "set_track", "track": "v", "fields": {"note": "picture"}},
    {"op": "set", "clip": "blue", "fields": {"note": "client wants this shorter"}}]"#;

fn ids(listing: &Value) -> Vec<&str> {
    listing["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|marker| marker["id"].as_str().unwrap())
        .collect()
}

#[test]
fn markers_name_moments_for_every_command() {
    let dir = workspace("markers");
    std::fs::write(dir.join("p.json"), COLORS).unwrap();

    let edited = ok(&dir, &["edit", "p.json", MARK]);
    let changes: Vec<&str> = edited["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    assert!(
        changes.contains(&r#"+ marker hook_end 4.200 note "hook ends""#)
            && changes.contains(&"+ marker wink on clip red at 1.500 (source 1.500)")
            && changes.contains(&r#"~ project note default -> "rough cut for the client""#),
        "{changes:#?}"
    );

    // The listing, in time order, with frames and what plays there.
    let listing = ok(&dir, &["markers", "p.json"]);
    assert_eq!(ids(&listing), ["wink", "hook_end", "b_roll", "outro"]);
    let marker = |id: &str| {
        listing["markers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|marker| marker["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(marker("hook_end")["frame"], 126);
    assert_eq!(marker("hook_end")["note"], "hook ends");
    assert_eq!(
        marker("hook_end")["playing"],
        json!([{"track": "v", "clip": "blue"}])
    );
    assert_eq!(marker("b_roll")["frames"], json!([150, 210]));
    assert_eq!(
        (
            marker("wink")["clip"].clone(),
            marker("wink")["source"].clone()
        ),
        (json!("red"), json!(1.5))
    );
    assert_eq!(marker("wink")["visible"], true);
    let listed = text(&dir, &["markers", "p.json"]);
    assert!(
        listed.contains("hook_end  4.200  frame 126, plays blue note \"hook ends\"\n")
            && listed.contains(
                "b_roll  5.000-7.000  frames 150-210, plays blue note \"needs b-roll\"\n"
            )
            && listed.contains("wink  1.500  frame 45, plays red on clip red (source 1.500)\n"),
        "{listed}"
    );

    // A marker is a time wherever one is taken.
    let frame =
        |at: &str| ok(&dir, &["frame", "p.json", "--at", at, "-o", "f.png"])["frame"].clone();
    assert_eq!(frame("@hook_end"), frame("4.2"));
    assert_eq!(frame("@hook_end"), 126);
    assert_eq!(frame("@b_roll.end-0.1"), 207);
    let described = text(&dir, &["describe", "p.json", "--at", "@hook_end"]);
    assert!(
        described.starts_with("at 4.200s (frame 126 of 360)\nv  blue")
            && described.contains("marker  hook_end  4.200 note \"hook ends\""),
        "{described}"
    );
    let overview = text(&dir, &["describe", "p.json"]);
    assert!(
        overview.contains("note \"rough cut for the client\"\nv video note \"picture\"\n")
            && overview.contains("  blue  4.000-8.000  rect 1x1 #0000ff note \"client wants this shorter\"\n")
            && overview.contains(
                "markers\n  wink  1.500 on clip red (source 1.500)\n  hook_end  4.200 note \"hook ends\"\n  b_roll  5.000-7.000 note \"needs b-roll\"\n  outro  8.000\n"
            ),
        "{overview}"
    );
    let part = text(&dir, &["describe", "p.json", "--range", "@b_roll"]);
    assert!(
        part.contains("showing 5.000-7.000") && !part.contains("markers\n  hook_end"),
        "{part}"
    );
    let clip = text(&dir, &["describe", "p.json", "--clip", "red"]);
    assert!(
        clip.contains("marker    wink  1.500 on clip red (source 1.500)\n"),
        "{clip}"
    );

    // The same render by markers and by numbers.
    let render = |range: &str, output: &str| {
        let answer = ok(
            &dir,
            &[
                "render",
                "p.json",
                "-o",
                output,
                "--range",
                range,
                "--no-cache",
            ],
        );
        (
            answer["frames"].clone(),
            std::fs::read(dir.join(output)).unwrap(),
        )
    };
    let (by_marker, marked) = render("@hook_end:@outro", "a.mp4");
    let (by_number, numbered) = render("4.2:8", "b.mp4");
    assert_eq!(by_marker, by_number);
    assert_eq!(by_marker, 114);
    assert!(marked == numbered, "the same range renders the same bytes");
    let (spanned, _) = render("@b_roll", "c.mp4");
    assert_eq!(spanned, 60);

    // A contact sheet of the named moments.
    let sheet = ok(&dir, &["sheet", "p.json", "--markers", "-o", "s.png"]);
    assert_eq!(
        sheet["cells"],
        json!([
            "wink 1.500s red",
            "hook_end 4.200s blue",
            "b_roll 5.000s blue",
            "b_roll.end 6.967s blue",
            "outro 8.000s green"
        ])
    );
    let some = ok(
        &dir,
        &[
            "sheet",
            "p.json",
            "--markers",
            "--range",
            "@hook_end:@outro",
            "-o",
            "s.png",
        ],
    );
    assert_eq!(some["cells"].as_array().unwrap().len(), 3);

    // Unknown markers are refused, naming those there are.
    for arguments in [
        &["frame", "p.json", "--at", "@nope", "-o", "f.png"][..],
        &["describe", "p.json", "--range", "@hook_end"],
        &[
            "render",
            "p.json",
            "-o",
            "x.mp4",
            "--range",
            "@outro:@hook_end",
        ],
        &["words", "p.json", "--range", "@nope"],
    ] {
        let (code, answer) = run(&dir, arguments);
        assert_eq!(code, 2, "{arguments:?}: {answer}");
        assert_eq!(answer["issues"][0]["code"], "invalid_argument", "{answer}");
    }
    let (_, answer) = run(&dir, &["frame", "p.json", "--at", "@nope", "-o", "f.png"]);
    assert_eq!(
        answer["issues"][0]["hint"],
        "markers: wink, hook_end, b_roll, outro"
    );

    // Cutting between markers moves the later ones and says what it did
    // to those it went through; undo brings them back.
    let before = ok(&dir, &["markers", "p.json"]);
    let cut = ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"{"op": "cut", "start": "@hook_end", "end": "@b_roll+1"}"#,
        ],
    );
    assert!(
        cut["notes"][0]
            .as_str()
            .unwrap()
            .starts_with("marker b_roll lost 1.000s to the removed 4.200-6.000"),
        "{cut}"
    );
    let after = ok(&dir, &["markers", "p.json"]);
    let start = |listing: &Value, id: &str| {
        listing["markers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|marker| marker["id"] == id)
            .unwrap()["start"]
            .clone()
    };
    assert_eq!(start(&after, "outro"), 6.2);
    assert_eq!(start(&after, "b_roll"), 4.2);
    ok(&dir, &["undo", "p.json"]);
    assert_eq!(ok(&dir, &["markers", "p.json"]), before);
}

/// A 10 s H.264 video, a keyframe every second: stream copy can use it.
fn write_source(path: &Path) {
    let options = EncodeOptions {
        preset: Some("ultrafast".into()),
        crf: Some(18),
        keyframe_interval: Some(30),
        ..Default::default()
    };
    let mut writer = Writer::create(path, 320, 180, FrameRate::new(30, 1), None, &options).unwrap();
    for n in 0..300u32 {
        writer
            .write_video(|[y, u, v], _| {
                for (i, value) in y.iter_mut().enumerate() {
                    *value = (16 + (i as u32 % 320 + n * 3) % 200) as u8;
                }
                u.fill(128);
                v.fill(128);
                Ok(())
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn markers_and_notes_change_nothing_rendered() {
    let dir = workspace("markers-render");
    write_source(&dir.join("a.mp4"));
    std::fs::write(
        dir.join("p.json"),
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [{"id": "v", "kind": "video", "clips": [
                {"id": "one", "asset": "a", "start": 0, "in": 1, "duration": 3.5},
                {"id": "two", "asset": "a", "start": 3.5, "in": 5.2, "duration": 3}]}]}"#,
    )
    .unwrap();
    let render = |output: &str, cache: bool| {
        let mut arguments = vec!["render", "p.json", "-o", output];
        if !cache {
            arguments.push("--no-cache");
        }
        let answer = ok(&dir, &arguments);
        (answer, std::fs::read(dir.join(output)).unwrap())
    };
    let (plain, plain_bytes) = render("plain.mp4", false);
    assert!(plain["copied_frames"].as_i64().unwrap() > 0, "{plain}");
    // Fills the cache.
    render("cached.mp4", true);

    ok(
        &dir,
        &[
            "edit",
            "p.json",
            r#"[{"op": "add_marker", "id": "start", "at": 0.5, "note": "the hook"},
                {"op": "add_marker", "id": "middle", "at": 2, "duration": 3},
                {"op": "add_marker", "id": "line", "clip": "two", "at": 6},
                {"op": "set_project", "fields": {"note": "draft"}},
                {"op": "set_track", "track": "v", "fields": {"note": "camera"}},
                {"op": "set", "clip": "one", "fields": {"note": "keep"}}]"#,
        ],
    );
    let (marked, marked_bytes) = render("marked.mp4", false);
    assert_eq!(marked["copied_frames"], plain["copied_frames"]);
    assert_eq!(marked["encoded_frames"], plain["encoded_frames"]);
    assert!(
        marked_bytes == plain_bytes,
        "markers changed the rendered file"
    );
    // Every piece encoded before is found in the cache.
    let (again, _) = render("again.mp4", true);
    assert_eq!(again["encoded_frames"], 0, "{again}");
    assert_eq!(again["cached_frames"], plain["encoded_frames"], "{again}");
}
