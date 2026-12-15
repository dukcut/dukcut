mod common;

use std::path::Path;
use std::process::{Command, Output};

use common::workspace;
use serde_json::Value;

fn invoke(dir: &Path, flags: &[&str], args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .env("DUKCUT_LOG", "off")
        .args(flags)
        .args(args)
        .output()
        .unwrap()
}

fn event_lines(output: &Output) -> Vec<Value> {
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("not JSON: {line}")))
        .collect()
}

#[test]
fn clap_usage_errors_use_the_invalid_answer_in_both_json_modes() {
    let dir = workspace("json-usage-error");
    for (args, command, diagnostic) in [
        (&[][..], "", "requires a subcommand"),
        (&["skills"][..], "skills", "requires a subcommand"),
        (&["probe"][..], "probe", "<FILE>"),
        (&["probe", "--typo"][..], "probe", "--typo"),
        (&["probe", "clip.mp4", "--fps", "bad"][..], "probe", "--fps"),
        (&["schema", "--ops", "--answers"][..], "schema", "--answers"),
        (
            &["skills", "install", "--typo"][..],
            "skills install",
            "--typo",
        ),
        (&["not-a-command"][..], "", "not-a-command"),
    ] {
        // Flags after the error still select JSON output.
        let plain = invoke(&dir, args, &["--json"]);
        assert_eq!(plain.status.code(), Some(2), "{plain:?}");
        assert!(plain.stderr.is_empty(), "{plain:?}");
        let answer: Value = serde_json::from_slice(&plain.stdout).unwrap();
        assert_eq!(answer["ok"], false);
        let issues = answer["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 1, "{answer}");
        let issue = &issues[0];
        assert_eq!(issue["code"], "invalid_argument");
        assert_eq!(issue["path"], "");
        assert!(issue["message"].as_str().unwrap().contains(diagnostic));
        assert!(issue["hint"].as_str().unwrap().contains("--help"));

        let streamed = invoke(&dir, &["--json"], &[args, &["--progress"]].concat());
        assert_eq!(streamed.status.code(), Some(2), "{streamed:?}");
        assert!(streamed.stderr.is_empty(), "{streamed:?}");
        let events = event_lines(&streamed);
        assert_eq!(events.first().unwrap()["event"], "started");
        assert_eq!(events.first().unwrap()["command"], command);
        let failed = events.last().unwrap();
        assert_eq!(failed["event"], "failed");
        assert_eq!(failed["exit"], 2);
        assert_eq!(failed["ok"], false);
        assert_eq!(failed["issues"], answer["issues"]);
        assert_eq!(failed["error"], issue["message"]);
    }
}

#[test]
fn help_version_and_a_flag_after_the_separator_follow_clap_output() {
    let dir = workspace("json-clap-text");
    for arg in ["--help", "--version"] {
        let printed = invoke(&dir, &["--json", "--progress"], &[arg]);
        assert!(printed.status.success(), "{printed:?}");
        assert!(printed.stderr.is_empty(), "{printed:?}");
        assert!(
            std::str::from_utf8(&printed.stdout)
                .unwrap()
                .contains("dukcut")
        );
        assert!(serde_json::from_slice::<Value>(&printed.stdout).is_err());
    }
    let failure = invoke(&dir, &[], &["probe", "--", "movie.mp4", "--json"]);
    assert_eq!(failure.status.code(), Some(2), "{failure:?}");
    assert!(failure.stdout.is_empty(), "{failure:?}");
    assert!(
        std::str::from_utf8(&failure.stderr)
            .unwrap()
            .contains("--json")
    );
}

#[test]
fn schemas_keep_their_payload_with_progress() {
    let dir = workspace("json-schema-progress");
    for selector in [None, Some("--ops"), Some("--transcript"), Some("--answers")] {
        let args: Vec<_> = ["schema"].into_iter().chain(selector).collect();
        let raw = invoke(&dir, &[], &args);
        assert!(raw.status.success(), "{raw:?}");
        let raw: Value = serde_json::from_slice(&raw.stdout).unwrap();
        let plain = invoke(&dir, &["--json"], &args);
        assert!(plain.status.success(), "{plain:?}");
        assert_eq!(serde_json::from_slice::<Value>(&plain.stdout).unwrap(), raw);

        let streamed = invoke(&dir, &["--json", "--progress"], &args);
        assert!(
            streamed.status.success(),
            "{}",
            String::from_utf8_lossy(&streamed.stderr)
        );
        let events = event_lines(&streamed);
        assert_eq!(events.first().unwrap()["command"], "schema");
        let mut answer = events.last().unwrap().as_object().unwrap().clone();
        assert_eq!(answer.remove("event"), Some("done".into()));
        assert!(answer.remove("t").unwrap().is_number());
        assert_eq!(Value::Object(answer), raw);
    }
}

#[test]
fn diff_returns_one_failure_with_issues_from_both_inputs() {
    let dir = workspace("json-diff-errors");
    let args = ["diff", "missing-before.json", "missing-after.json"];
    let plain = invoke(&dir, &["--json"], &args);
    assert_eq!(plain.status.code(), Some(2), "{plain:?}");
    let answer: Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert_eq!(answer["ok"], false);
    let issues = answer["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2, "{answer}");
    for (issue, input) in issues.iter().zip(&args[1..]) {
        assert_eq!(issue["code"], "unreadable_project");
        assert!(issue["message"].as_str().unwrap().contains(*input));
    }

    let streamed = invoke(&dir, &["--json", "--progress"], &args);
    assert_eq!(streamed.status.code(), Some(2), "{streamed:?}");
    let events = event_lines(&streamed);
    assert_eq!(events.first().unwrap()["event"], "started");
    let failed = events.last().unwrap();
    assert_eq!(failed["event"], "failed");
    assert_eq!(failed["issues"], answer["issues"]);
    assert!(events.iter().all(|line| line["event"] != "done"));
}
