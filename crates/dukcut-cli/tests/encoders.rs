//! `render --encoder` and `dukcut encoders`: what each refusal exits with,
//! and the answer that says which encoder wrote the video. Previews, and
//! `watch` run as an agent runs it, in the background reading its events.

mod common;

use common::{run, workspace};
use serde_json::{Value, json};

#[test]
fn encoders_are_listed_and_a_family_that_cannot_write_the_codec_is_an_invalid_argument() {
    let dir = workspace("encoders");
    std::fs::write(
        dir.join("p.json"),
        r##"{"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
            "tracks": [{"id": "v", "kind": "video", "clips": [
              {"id": "red", "start": 0, "duration": 0.2,
               "shape": {"size": [1, 1], "color": "#ff0000"}}]}]}"##,
    )
    .unwrap();

    let (code, answer) = run(&dir, &["encoders"]);
    assert_eq!(code, 0);
    let entries = answer["encoders"].as_array().unwrap();
    let find = |codec: &str, kind: &str| {
        entries
            .iter()
            .find(|e| e["codec"] == codec && e["kind"] == kind)
            .unwrap_or_else(|| panic!("no {codec} {kind} in {answer}"))
    };
    assert_eq!(find("h264", "software")["encoder"], "libx264");
    assert_eq!(find("h264", "nvenc")["encoder"], "h264_nvenc");
    assert_eq!(
        find("prores", "videotoolbox")["encoder"],
        "prores_videotoolbox"
    );
    let nvenc_here = find("h264", "nvenc")["available"] == true;

    // A plain render names its encoder and has nothing to note.
    let (code, answer) = run(&dir, &["render", "p.json", "-o", "plain.mp4"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["encoder"], "libx264");
    assert!(answer["encoder_note"].is_null());

    // The argument is at fault: exit 2, before the project is read.
    let (code, answer) = run(
        &dir,
        &[
            "render",
            "p.json",
            "-o",
            "a.mov",
            "--codec",
            "prores",
            "--encoder",
            "nvenc",
        ],
    );
    assert_eq!(code, 2, "{answer}");
    assert_eq!(answer["issues"][0]["code"], "invalid_argument");
    let (code, _) = run(
        &dir,
        &["render", "p.json", "-o", "a.wav", "--encoder", "qsv"],
    );
    assert_eq!(code, 2);

    // The machine lacks it: exit 1, with what it has instead.
    if !nvenc_here {
        let (code, answer) = run(
            &dir,
            &["render", "p.json", "-o", "n.mp4", "--encoder", "nvenc"],
        );
        assert_eq!(code, 1, "{answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.contains("--encoder nvenc cannot encode h264"),
            "{error}"
        );
    }
}

/// Two halves of a second, red then blue, 64×36 at 10 fps.
fn halves(second: &str) -> String {
    format!(
        r##"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 10}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
              {{"id": "a", "shape": {{"size": [1, 1], "color": "#ff0000"}}, "start": 0, "duration": 0.5}},
              {{"id": "b", "shape": {{"size": [1, 1], "color": "{second}"}}, "start": 0.5, "duration": 0.5}}]}}]}}"##
    )
}

#[cfg(unix)]
#[test]
fn a_preview_has_its_own_file_and_watch_renders_each_change_and_outlives_mistakes() {
    use std::io::BufRead;
    use std::time::Duration;

    let dir = workspace("watch");
    let project = dir.join("p.json");
    std::fs::write(&project, halves("#0000ff")).unwrap();
    let rendered = common::ok(&dir, &["render", "p.json", "--preview"]);
    assert!(
        rendered["output"]
            .as_str()
            .unwrap()
            .ends_with("p.preview.mp4")
    );
    assert_eq!(rendered["frames"], 10);

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(&dir)
        .env("DUKCUT_LOG", "off")
        .args(["--json", "watch", "p.json", "--changed"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Lines as they come, read apart so a wait can give up.
    let (lines, events) = std::sync::mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let _ = lines.send(line.unwrap());
        }
    });
    let next = || -> Value {
        let line = events
            .recv_timeout(Duration::from_secs(60))
            .expect("an event from watch");
        let event: Value =
            serde_json::from_str(&line).unwrap_or_else(|_| panic!("not JSON: {line}"));
        // Without --progress, watch's own events alone, without `t`.
        assert!(event.get("t").is_none(), "{event}");
        event
    };
    let watching = next();
    assert_eq!(
        (&watching["event"], &watching["scale"]),
        (&json!("watching"), &json!(0.5))
    );
    let first = next();
    assert_eq!(first["event"], "rendered", "{first}");
    assert_eq!(
        (&first["width"], &first["height"]),
        (&json!(32), &json!(18))
    );
    assert_eq!(first["changed"], Value::Null);
    // The same preview as `render --preview`: every piece from the cache.
    assert_eq!(first["cached_frames"], 10, "{first}");

    // An edit to the second half: that is what changed, and is rendered
    // to a file of its own too.
    std::fs::write(&project, halves("#00ff00")).unwrap();
    let second = next();
    assert_eq!(second["event"], "rendered", "{second}");
    assert_eq!(second["changed"], json!([0.5, 1.0]));
    assert!(dir.join("p.preview.changed.mp4").is_file());

    // A broken project is reported, the video kept, and the watch goes on.
    std::fs::write(&project, "{\"version\": 1,").unwrap();
    let broken = next();
    assert_eq!(broken["event"], "invalid", "{broken}");
    assert_eq!(broken["issues"][0]["code"], "invalid_json");
    assert!(dir.join("p.preview.mp4").is_file());
    std::fs::write(&project, halves("#ffffff")).unwrap();
    let mended = next();
    assert_eq!(mended["event"], "rendered", "{mended}");
    assert_eq!(mended["changed"], json!([0.5, 1.0]));
    assert!(mended["elapsed"].is_number(), "{mended}");
    // SIGTERM while it waits: it ends as `render` would, with nothing more
    // printed without --progress.
    let stopped = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(stopped.success());
    assert_eq!(child.wait().unwrap().code(), Some(143));
    assert!(events.recv_timeout(Duration::from_secs(5)).is_err());
    // Nothing half-written is left beside the outputs.
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".part"))
        .collect();
    assert!(names.is_empty(), "{names:?}");
}

#[test]
fn render_creates_missing_directories_and_accepts_directory_output_paths() {
    let dir = workspace("render-output-paths");
    let main_dir = dir.join("videos/main");
    let ep2_dir = dir.join("videos/episode-2");
    std::fs::create_dir_all(&main_dir).unwrap();
    std::fs::create_dir_all(&ep2_dir).unwrap();
    std::fs::write(main_dir.join("project.json"), halves("#0000ff")).unwrap();
    std::fs::write(ep2_dir.join("project.json"), halves("#00ff00")).unwrap();

    // Directory path with trailing slash, created automatically; project.json
    // is named after its video folder.
    let rendered = common::ok(
        &dir,
        &["render", "videos/main/project.json", "-o", "renders/"],
    );
    assert_eq!(rendered["output"], "renders/main.mp4");
    assert!(dir.join("renders/main.mp4").is_file());

    // Existing directory path without trailing slash: second video gets its
    // own file name and does not overwrite main.mp4.
    let rendered = common::ok(
        &dir,
        &["render", "videos/episode-2/project.json", "-o", "renders"],
    );
    assert_eq!(rendered["output"], "renders/episode-2.mp4");
    assert!(dir.join("renders/episode-2.mp4").is_file());
    assert!(dir.join("renders/main.mp4").is_file());

    // Running from inside a video's folder still names project.json after the
    // video directory.
    let rendered = common::ok(
        &ep2_dir,
        &["render", "project.json", "-o", "../../renders", "--preview"],
    );
    assert_eq!(rendered["output"], "../../renders/episode-2.preview.mp4");
    assert!(dir.join("renders/episode-2.preview.mp4").is_file());

    // Nested file path whose parent directories do not exist yet.
    let rendered = common::ok(
        &dir,
        &[
            "render",
            "videos/main/project.json",
            "-o",
            "exports/final/cut.mp4",
        ],
    );
    assert_eq!(rendered["output"], "exports/final/cut.mp4");
    assert!(dir.join("exports/final/cut.mp4").is_file());

    // An invalid project must not create the requested output directory.
    std::fs::write(dir.join("bad.json"), "{\"version\": 1}").unwrap();
    let (code, _) = run(&dir, &["render", "bad.json", "-o", "never-created/out.mp4"]);
    assert_eq!(code, 2);
    assert!(!dir.join("never-created").exists());
}
