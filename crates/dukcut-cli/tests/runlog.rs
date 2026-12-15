//! The run log: a JSON line per run, with what a render measured and why a
//! run failed, and none when it is turned off; and the progress of a run as
//! JSON lines, up to a cancelled render.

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
    assert!(runs.iter().all(|line| line.get("killed").is_none()));
    // A render that finished leaves nothing in `running/`.
    assert_eq!(std::fs::read_dir(log.join("running")).unwrap().count(), 0);

    // Turned off, nothing is written.
    assert_eq!(dukcut(&dir, "off", &["validate", "p.json"]), 0);
    assert_eq!(lines(&log).len(), 4);
}

#[test]
fn a_killed_run_is_logged_by_the_next_one() {
    let dir = workspace("runlog-killed");
    let log = dir.join("log");
    let logged = log.to_str().unwrap();
    // Long enough that it is still rendering when it is killed.
    std::fs::write(
        dir.join("p.json"),
        r##"{"version": 1, "output": {"width": 640, "height": 360, "fps": 30},
            "tracks": [{"id": "v", "kind": "video", "clips": [
              {"id": "red", "start": 0, "duration": 600,
               "shape": {"size": [1, 1], "color": "#ff0000"}}]}]}"##,
    )
    .unwrap();

    // A quick command holds nothing while it runs.
    assert_eq!(dukcut(&dir, logged, &["validate", "p.json"]), 0);
    let running = log.join("running");
    let held = || {
        std::fs::read_dir(&running)
            .map(|entries| entries.count())
            .unwrap_or(0)
    };
    assert_eq!(held(), 0);

    let mut child = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(&dir)
        .env("DUKCUT_LOG", logged)
        .args(["render", "p.json", "-o", "out.mp4"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let waited = std::time::Instant::now();
    while held() == 0 {
        assert!(waited.elapsed().as_secs() < 30, "the render never started");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(lines(&log).len(), 1, "a killed run writes nothing itself");

    // The next run, whatever it is, writes the killed run's line.
    assert_eq!(dukcut(&dir, logged, &["validate", "p.json"]), 0);
    let runs = lines(&log);
    assert_eq!(runs.len(), 3, "{runs:?}");
    let killed = &runs[1];
    assert_eq!(killed["command"], "render", "{killed}");
    assert_eq!(killed["killed"], true, "{killed}");
    assert_eq!(killed["pid"], child.id(), "{killed}");
    assert_eq!(
        killed["args"],
        serde_json::json!(["render", "p.json", "-o", "out.mp4"])
    );
    assert!(killed.get("exit").is_none(), "{killed}");
    assert!(killed.get("elapsed").is_none(), "{killed}");
    assert!(killed["error"].is_string(), "{killed}");
    assert_eq!(runs[2]["command"], "validate");
    assert!(runs[2].get("killed").is_none());
    assert_eq!(held(), 0);

    // Only once.
    assert_eq!(dukcut(&dir, logged, &["validate", "p.json"]), 0);
    assert_eq!(lines(&log).len(), 4);
}

/// A project of `seconds` of a square crossing a 64x36 frame, so no two
/// pieces show the same and each must be encoded.
fn moving(dir: &Path, name: &str, seconds: u32) {
    std::fs::write(
        dir.join(name),
        format!(
            r##"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30}},
            "tracks": [{{"id": "v", "kind": "video", "clips": [
              {{"id": "red", "start": 0, "duration": {seconds},
               "shape": {{"size": [0.5, 0.5], "color": "#ff0000"}},
               "position": [{{"t": 0, "v": [-1, 0]}}, {{"t": {seconds}, "v": [1, 0]}}]}}]}}]}}"##
        ),
    )
    .unwrap();
}

/// Runs `dukcut --json --progress …` in `dir`: its exit code and its lines.
fn events(dir: &Path, arguments: &[&str]) -> (i32, Vec<Value>) {
    let output = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .env("DUKCUT_LOG", "off")
        .args(["--json", "--progress"])
        .args(arguments)
        .output()
        .unwrap();
    let lines = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("not JSON: {line}")))
        .collect();
    (output.status.code().unwrap(), lines)
}

fn named<'a>(lines: &'a [Value], event: &str) -> Vec<&'a Value> {
    lines.iter().filter(|line| line["event"] == event).collect()
}

#[test]
fn progress_comes_as_json_lines_and_changes_nothing_rendered() {
    let dir = workspace("progress");
    moving(&dir, "p.json", 2);

    // Without --progress, the answer alone, as before.
    let plain = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(&dir)
        .env("DUKCUT_LOG", "off")
        .args(["--json", "render", "p.json", "-o", "a.mp4"])
        .output()
        .unwrap();
    let plain: Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert_eq!(plain["encoded_frames"], 60, "{plain}");

    let (code, lines) = events(&dir, &["render", "p.json", "-o", "b.mp4", "--no-cache"]);
    assert_eq!(code, 0, "{lines:?}");
    let t: Vec<f64> = lines
        .iter()
        .map(|line| line["t"].as_f64().unwrap())
        .collect();
    assert!(t.windows(2).all(|t| t[0] <= t[1]), "{t:?}");
    assert_eq!(lines[0]["event"], "started");
    assert_eq!(lines[0]["command"], "render");
    let plan = named(&lines, "plan");
    assert_eq!(plan.len(), 1, "{lines:?}");
    assert_eq!(
        (
            plan[0]["frames"].as_i64(),
            plan[0]["encode_frames"].as_i64()
        ),
        (Some(60), Some(60))
    );
    let stages: Vec<&str> = named(&lines, "stage")
        .iter()
        .map(|line| line["stage"].as_str().unwrap())
        .collect();
    assert_eq!(stages, ["preparing", "pieces", "assembling"]);
    let fractions: Vec<f64> = named(&lines, "progress")
        .iter()
        .map(|line| line["fraction"].as_f64().unwrap())
        .collect();
    assert!(fractions.windows(2).all(|f| f[0] <= f[1]), "{fractions:?}");
    assert_eq!(fractions.last(), Some(&1.0), "{lines:?}");
    // The answer is the last line, the same as without --progress.
    let done = lines.last().unwrap();
    assert_eq!(done["event"], "done");
    let mut answer = done.as_object().unwrap().clone();
    answer.remove("event");
    answer.remove("t");
    let keys = |object: &serde_json::Map<String, Value>| object.keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&answer), keys(plain.as_object().unwrap()));
    assert_eq!(answer["encoded_frames"], 60);
    // Watching changes no byte.
    let bytes = |name: &str| std::fs::read(dir.join(name)).unwrap();
    assert!(bytes("a.mp4") == bytes("b.mp4"), "the outputs differ");

    // Everything cached, which the plan says at once.
    let (code, lines) = events(&dir, &["render", "p.json", "-o", "c.mp4"]);
    assert_eq!(code, 0);
    let plan = named(&lines, "plan")[0];
    assert_eq!(plan["cached_frames"], 60, "{plan}");
    assert_eq!(plan["encode_frames"], 0, "{plan}");
    assert_eq!(plan["cached_pieces"], 1, "{plan}");
    assert!(bytes("a.mp4") == bytes("c.mp4"), "the outputs differ");

    // A preview counts its own frames and pieces, none of them cached by
    // the full renders, and ends at fraction 1 too.
    let (code, lines) = events(&dir, &["render", "p.json", "--preview"]);
    assert_eq!(code, 0, "{lines:?}");
    let plan = named(&lines, "plan")[0];
    assert_eq!(
        (&plan["frames"], &plan["encode_frames"], &plan["pieces"]),
        (&60.into(), &60.into(), &1.into()),
        "{plan}"
    );
    let last = named(&lines, "progress").last().copied().unwrap();
    assert_eq!(last["fraction"], 1.0, "{last}");
    assert_eq!(lines.last().unwrap()["output"], "p.preview.mp4");

    // A failure is the last line, with the exit status.
    let (code, lines) = events(&dir, &["render", "missing.json"]);
    assert_eq!(code, 2);
    let failed = lines.last().unwrap();
    assert_eq!(
        (&failed["event"], &failed["exit"]),
        (&"failed".into(), &2.into())
    );
    assert!(!failed["issues"].as_array().unwrap().is_empty(), "{failed}");
    let (code, lines) = events(&dir, &["render", "p.json", "-o", "p.json/x.mp4"]);
    assert_eq!(code, 1);
    let failed = lines.last().unwrap();
    assert_eq!(
        (&failed["event"], &failed["exit"]),
        (&"failed".into(), &1.into())
    );
    assert!(failed["error"].is_string(), "{failed}");
}

#[cfg(unix)]
#[test]
fn a_cancelled_render_keeps_its_pieces_and_leaves_no_output() {
    use std::io::BufRead;

    let dir = workspace("progress-cancelled");
    let log = dir.join("log");
    // Far longer than the test waits.
    moving(&dir, "p.json", 3600);
    let mut child = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(&dir)
        .env("DUKCUT_LOG", &log)
        .args(["--json", "--progress", "render", "p.json", "-o", "out.mp4"])
        .args(["--workers", "1"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut printed = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    // Once two pieces are encoded (one worker takes them in order), however
    // slow the machine.
    for line in printed.by_ref() {
        let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if line["event"] == "progress" && line["done"].as_f64().is_some_and(|done| done >= 120.0) {
            break;
        }
        assert_ne!(line["event"], "done", "it finished before it was stopped");
    }
    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let rest: Vec<Value> = printed
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect();
    assert_eq!(child.wait().unwrap().code(), Some(143));
    let last = rest.last().unwrap();
    assert_eq!(last["event"], "cancelled", "{rest:?}");
    assert_eq!(
        (&last["signal"], &last["exit"]),
        (&"SIGTERM".into(), &143.into())
    );

    // Nothing under the output's name, no partial file, no half piece.
    let names = |dir: &Path| -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    };
    let here = names(&dir);
    assert!(!here.iter().any(|name| name.contains("out")), "{here:?}");
    let cached = names(&dir.join(".dukcut/cache"));
    assert!(
        !cached.iter().any(|name| name.contains("part")),
        "{cached:?}"
    );
    // The run log has its line, with its exit status: it was not killed.
    let runs = lines(&log);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["exit"], 143);
    assert_eq!(runs[0]["error"], "cancelled by SIGTERM");

    // The pieces it finished are used again.
    let (code, again) = events(
        &dir,
        &["render", "p.json", "-o", "start.mp4", "--range", "0:4"],
    );
    assert_eq!(code, 0);
    let plan = named(&again, "plan")[0];
    assert_eq!(plan["cached_frames"], 120, "{plan}");
}

#[cfg(unix)]
#[test]
fn a_cancelled_render_without_progress_returns_one_json_error() {
    let dir = workspace("json-cancelled");
    moving(&dir, "p.json", 3600);
    let mut child = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(&dir)
        .env("DUKCUT_LOG", "off")
        .args(["--json", "render", "p.json", "-o", "result/out.mp4"])
        .args(["--workers", "1"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // The renderer creates the output directory after installing its signal handler.
    let waited = std::time::Instant::now();
    while !dir.join("result").is_dir() {
        if child.try_wait().unwrap().is_some() {
            panic!(
                "the render exited early: {:?}",
                child.wait_with_output().unwrap()
            );
        }
        if waited.elapsed().as_secs() >= 30 {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the render never started");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let cancelled = child.wait_with_output().unwrap();
    assert_eq!(cancelled.status.code(), Some(143), "{cancelled:?}");
    let answer: Value = serde_json::from_slice(&cancelled.stdout).unwrap();
    assert_eq!(
        answer,
        serde_json::json!({"ok": false, "error": "cancelled by SIGTERM"})
    );
    assert!(!dir.join("result/out.mp4").exists());
}

#[cfg(unix)]
#[test]
fn watch_reports_each_renders_progress_and_a_signal_stops_it_cleanly() {
    use std::io::BufRead;

    let dir = workspace("progress-watch");
    let log = dir.join("log");
    moving(&dir, "short.json", 2);
    // Far longer than the test waits.
    moving(&dir, "long.json", 3600);
    let watch = |project: &str| {
        Command::new(env!("CARGO_BIN_EXE_dukcut"))
            .current_dir(&dir)
            .env("DUKCUT_LOG", &log)
            .args(["--json", "--progress", "watch", project, "--workers", "1"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let parse = |line: std::io::Result<String>| -> Value {
        let line = line.unwrap();
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("not JSON: {line}"))
    };
    let stop = |child: &std::process::Child| {
        let killed = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
    };

    // A render's events come between `watching` and `rendered`, every
    // line with `event` and `t`; a signal while it waits ends it.
    let mut child = watch("short.json");
    let mut printed = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let mut seen = Vec::new();
    for line in printed.by_ref() {
        let line = parse(line);
        let rendered = line["event"] == "rendered";
        seen.push(line);
        if rendered {
            break;
        }
    }
    stop(&child);
    seen.extend(printed.map(parse));
    assert_eq!(child.wait().unwrap().code(), Some(143));
    let names: Vec<&str> = seen
        .iter()
        .map(|line| line["event"].as_str().unwrap())
        .collect();
    assert_eq!(names[..2], ["started", "watching"], "{names:?}");
    let rendered = names.iter().position(|e| *e == "rendered").unwrap();
    assert!(names[2..rendered].contains(&"plan"), "{names:?}");
    let between = &seen[2..rendered];
    let last = named(between, "progress").last().copied().unwrap();
    assert_eq!(
        (&last["done"], &last["fraction"]),
        (&60.0.into(), &1.0.into())
    );
    assert_eq!(seen[rendered]["frames"], 60);
    let t: Vec<f64> = seen
        .iter()
        .map(|line| line["t"].as_f64().unwrap())
        .collect();
    assert!(t.windows(2).all(|t| t[0] <= t[1]), "{t:?}");
    let cancelled = seen.last().unwrap();
    assert_eq!(
        (&cancelled["event"], &cancelled["stage"], &cancelled["exit"]),
        (&"cancelled".into(), &"watching".into(), &143.into()),
        "{seen:?}"
    );

    // Stopped during a render: no video, no hidden file of it, its
    // finished pieces kept.
    let mut child = watch("long.json");
    let mut printed = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    for line in printed.by_ref() {
        let line = parse(line);
        // While planning, a progress heartbeat can still have a null frame count.
        if line["event"] == "progress" && line["done"].as_f64().is_some_and(|done| done >= 60.0) {
            break;
        }
        assert_ne!(
            line["event"], "rendered",
            "it finished before it was stopped"
        );
    }
    stop(&child);
    let rest: Vec<Value> = printed.map(parse).collect();
    assert_eq!(child.wait().unwrap().code(), Some(143));
    let last = rest.last().unwrap();
    assert_eq!(
        (&last["event"], &last["stage"]),
        (&"cancelled".into(), &"pieces".into())
    );
    let here: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !here
            .iter()
            .any(|name| name.contains("long") && name != "long.json"),
        "{here:?}"
    );
    assert!(!here.iter().any(|name| name.contains(".part")), "{here:?}");
    let (code, again) = events(
        &dir,
        &["render", "long.json", "--preview", "--range", "0:2"],
    );
    assert_eq!(code, 0);
    assert_eq!(named(&again, "plan")[0]["cached_frames"], 60, "{again:?}");

    // Each watch has its line in the run log, stopped rather than killed.
    let runs = lines(&log);
    let watches: Vec<&Value> = runs
        .iter()
        .filter(|run| run["command"] == "watch")
        .collect();
    assert_eq!(watches.len(), 2, "{runs:?}");
    for run in watches {
        assert_eq!(
            (&run["exit"], &run["error"]),
            (&143.into(), &"cancelled by SIGTERM".into())
        );
        assert!(run.get("killed").is_none(), "{run}");
    }
}
