//! Transcripts end to end, run as a caller would run them: `transcribe
//! --import`, linking one to an asset, `words`, cutting by words, and
//! subtitles from a transcript.

mod common;

use std::path::{Path, PathBuf};

use common::{ok, run, text, workspace};
use serde_json::{Value, json};

/// 20 s of near silence as a 16 kHz mono WAV file: a source to hang a
/// transcript on.
fn write_wav(path: &Path) {
    let rate = 16_000u32;
    let samples: Vec<i16> = (0..rate * 20).map(|i| ((i % 7) as i16 - 3) * 4).collect();
    common::write_wav(path, rate, 1, &samples);
}

/// What `talk.wav` says, in OpenAI Whisper's JSON (the `whisper`
/// command's `--word_timestamps True --output_format json`).
const SAID: &str = r#"{"text": "...", "language": "en", "segments": [
  {"id": 0, "seek": 0, "start": 0.5, "end": 4.0, "text": " Hello everyone, um welcome to the show.", "tokens": [], "temperature": 0.0, "avg_logprob": -0.2, "compression_ratio": 1.1, "no_speech_prob": 0.01,
   "words": [{"word": " Hello", "start": 0.5, "end": 0.9, "probability": 0.99}, {"word": " everyone,", "start": 1.0, "end": 1.6, "probability": 0.98},
             {"word": " um", "start": 2.0, "end": 2.3, "probability": 0.6}, {"word": " welcome", "start": 2.6, "end": 3.1, "probability": 0.97},
             {"word": " to", "start": 3.1, "end": 3.3, "probability": 0.99}, {"word": " the", "start": 3.3, "end": 3.4, "probability": 0.99},
             {"word": " show.", "start": 3.4, "end": 3.9, "probability": 0.95}]},
  {"id": 1, "seek": 0, "start": 10.0, "end": 14.0, "text": " Today we talk about pricing. Uh, pricing matters.", "tokens": [], "temperature": 0.0, "avg_logprob": -0.2, "compression_ratio": 1.1, "no_speech_prob": 0.01,
   "words": [{"word": " Today", "start": 10.2, "end": 10.6, "probability": 0.99}, {"word": " we", "start": 10.7, "end": 10.8, "probability": 0.99},
             {"word": " talk", "start": 10.9, "end": 11.2, "probability": 0.99}, {"word": " about", "start": 11.2, "end": 11.5, "probability": 0.99},
             {"word": " pricing.", "start": 11.6, "end": 12.2, "probability": 0.9}, {"word": " Uh,", "start": 12.6, "end": 12.9, "probability": 0.5},
             {"word": " pricing", "start": 13.0, "end": 13.4, "probability": 0.9}, {"word": " matters.", "start": 13.5, "end": 14.0, "probability": 0.9}]}]}"#;

/// `talk.wav` from 0 for 4 s, then from 10 at double speed for 2 s.
const PROJECT: &str = r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
  "assets": {"talk": {"path": "talk.wav"}},
  "tracks": [{"id": "a", "kind": "audio", "clips": [
    {"id": "c1", "asset": "talk", "start": 0, "duration": 4},
    {"id": "c2", "asset": "talk", "start": 4, "in": 10, "duration": 2, "speed": 2}]}]}"#;

/// A project with `talk.wav` and its transcript, imported and linked.
fn linked(name: &str) -> PathBuf {
    let dir = workspace(name);
    write_wav(&dir.join("talk.wav"));
    std::fs::write(dir.join("said.json"), SAID).unwrap();
    std::fs::write(dir.join("project.json"), PROJECT).unwrap();
    let (code, answer) = run(&dir, &["transcribe", "talk.wav", "--import", "said.json"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["output"], json!("talk.wav.transcript.json"));
    assert_eq!(answer["words"], json!(15));
    let (code, answer) = run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "set_asset", "id": "talk", "fields": {"transcript": "talk.wav.transcript.json"}}"#,
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        answer["changes"],
        json!(["~ asset talk transcript none -> talk.wav.transcript.json"])
    );
    dir
}

fn said(answer: &Value) -> Vec<(String, f64, f64, String)> {
    answer["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| {
            (
                word["text"].as_str().unwrap().to_string(),
                word["start"].as_f64().unwrap(),
                word["end"].as_f64().unwrap(),
                word["clip"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn transcribe_imports_other_tools_transcripts() {
    let dir = workspace("transcribe-import");
    write_wav(&dir.join("talk.wav"));
    // whisper.cpp's `-ojf`, cut down: tokens are pieces of words.
    let whisper = r#"{"systeminfo": "", "params": {"model": "ggml-base.en.bin", "language": "en", "translate": false},
        "result": {"language": "en"}, "transcription": [{"timestamps": {"from": "00:00:00,000", "to": "00:00:02,000"},
        "offsets": {"from": 0, "to": 2000}, "text": " Hello world.", "tokens": [
          {"text": "[_BEG_]", "timestamps": {"from": "00:00:00,000", "to": "00:00:00,000"}, "offsets": {"from": 0, "to": 0}, "id": 50363, "p": 0.9, "t_dtw": -1},
          {"text": " Hel", "timestamps": {"from": "00:00:00,100", "to": "00:00:00,300"}, "offsets": {"from": 100, "to": 300}, "id": 1, "p": 0.8, "t_dtw": -1},
          {"text": "lo", "timestamps": {"from": "00:00:00,300", "to": "00:00:00,600"}, "offsets": {"from": 300, "to": 600}, "id": 2, "p": 1.0, "t_dtw": -1},
          {"text": " world", "timestamps": {"from": "00:00:00,700", "to": "00:00:01,200"}, "offsets": {"from": 700, "to": 1200}, "id": 3, "p": 0.9, "t_dtw": -1},
          {"text": ".", "timestamps": {"from": "00:00:01,200", "to": "00:00:01,900"}, "offsets": {"from": 1200, "to": 1900}, "id": 4, "p": 0.9, "t_dtw": -1}]}]}"#;
    std::fs::write(dir.join("whisper.json"), whisper).unwrap();
    let (code, answer) = run(
        &dir,
        &[
            "transcribe",
            "talk.wav",
            "--import",
            "whisper.json",
            "-o",
            "w.json",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["language"], json!("en"));
    assert_eq!(answer["estimated_words"], json!(0));
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("w.json")).unwrap()).unwrap();
    assert_eq!(written["version"], json!(1));
    assert_eq!(
        written["segments"][0]["words"],
        json!([
            {"text": "Hello", "start": 0.1, "end": 0.6, "probability": 0.9},
            {"text": "world.", "start": 0.7, "end": 1.2, "probability": 0.9}
        ])
    );

    // Subtitles have no word times: they are spread, and said to be.
    std::fs::write(
        dir.join("talk.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nHi there\n",
    )
    .unwrap();
    let (code, answer) = run(&dir, &["transcribe", "talk.wav", "--import", "talk.srt"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["estimated_words"], json!(2));
    let printed = text(&dir, &["transcribe", "talk.wav", "--import", "talk.srt"]);
    assert!(
        printed.contains("2 of the words have times guessed"),
        "{printed}"
    );

    // A file it cannot place, and a media file that is not there.
    std::fs::write(dir.join("notes.json"), r#"{"notes": []}"#).unwrap();
    let (code, answer) = run(&dir, &["transcribe", "talk.wav", "--import", "notes.json"]);
    assert_eq!(code, 1);
    assert!(answer["error"].as_str().unwrap().contains("transcription"));
    let (code, _) = run(&dir, &["transcribe", "gone.wav", "--import", "talk.srt"]);
    assert_eq!(code, 1);
}

#[cfg(not(feature = "whisper"))]
#[test]
fn without_speech_recognition_transcribe_says_how_to_get_it() {
    let dir = workspace("transcribe-unavailable");
    write_wav(&dir.join("talk.wav"));
    let (code, answer) = run(&dir, &["transcribe", "talk.wav"]);
    assert_eq!(code, 1);
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.contains("--features whisper") && error.contains("--import"),
        "{error}"
    );
}

#[test]
fn a_prompt_is_for_recognition_only() {
    let dir = workspace("transcribe-prompt");
    write_wav(&dir.join("talk.wav"));
    std::fs::write(dir.join("said.json"), SAID).unwrap();
    let (code, answer) = run(
        &dir,
        &[
            "transcribe",
            "talk.wav",
            "--import",
            "said.json",
            "--prompt",
            "TheGrefg",
        ],
    );
    assert_eq!(code, 1);
    assert!(
        answer["error"].as_str().unwrap().contains("--prompt"),
        "{answer}"
    );
    assert!(!dir.join("talk.wav.transcript.json").exists());
}

#[test]
fn words_places_what_is_said_on_the_timeline() {
    let dir = linked("words-timeline");
    let (code, answer) = run(&dir, &["words", "project.json"]);
    assert_eq!(code, 0, "{answer}");
    let words = said(&answer);
    // c1 as in the source; c2 from 4 s, reading source 10 s on at speed 2.
    assert_eq!(words.len(), 15);
    assert_eq!(words[0], ("Hello".into(), 0.5, 0.9, "c1".into()));
    assert_eq!(words[7], ("Today".into(), 4.1, 4.3, "c2".into()));
    assert_eq!(words[14], ("matters.".into(), 5.75, 6.0, "c2".into()));
    assert_eq!(answer["words"][7]["source_start"], json!(10.2));
    assert_eq!(answer["words"][7]["probability"], json!(0.99));
    assert_eq!(
        answer["lines"][0]["text"],
        json!("Hello everyone, um welcome to the show.")
    );

    let (_, answer) = run(&dir, &["words", "project.json", "--range", "4:5"]);
    let texts: Vec<String> = said(&answer).into_iter().map(|word| word.0).collect();
    assert_eq!(texts, ["Today", "we", "talk", "about", "pricing."]);
    let (_, answer) = run(&dir, &["words", "project.json", "--clip", "c1"]);
    assert_eq!(said(&answer).len(), 7);

    let printed = text(&dir, &["words", "project.json"]);
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(
        lines[0],
        "    0.500  c1  Hello everyone, um welcome to the show."
    );
    assert_eq!(lines[1], "    4.100  c2  Today we talk about pricing.");
}

#[test]
fn find_says_where_and_cut_ranges_removes_it() {
    let dir = linked("words-find");
    let (code, answer) = run(
        &dir,
        &[
            "words",
            "project.json",
            "--find",
            "UM",
            "--find",
            "uh",
            "--find",
            "talk about pricing",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let matches = answer["matches"].as_array().unwrap();
    let found: Vec<(f64, f64, &str)> = matches
        .iter()
        .map(|m| {
            (
                m["start"].as_f64().unwrap(),
                m["end"].as_f64().unwrap(),
                m["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (2.0, 2.3, "um"),
            (4.45, 5.1, "talk about pricing."),
            (5.3, 5.45, "Uh,")
        ]
    );
    assert_eq!(matches[0]["clips"], json!(["c1"]));
    assert_eq!(matches[0]["previous_end"], json!(1.6));
    assert_eq!(matches[0]["next_start"], json!(2.6));
    assert_eq!(matches[2]["words"][0]["source_start"], json!(12.6));
    let printed = text(&dir, &["words", "project.json", "--find", "pricing"]);
    assert!(printed.ends_with("2 matches\n"), "{printed}");

    // Each filler and the pause after it, in times from before the edit.
    let (code, answer) = run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "cut_ranges", "ranges": [[5.3, 5.5], [2.0, 2.6]]}"#,
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let (_, answer) = run(&dir, &["words", "project.json"]);
    let words = said(&answer);
    let texts: Vec<&str> = words.iter().map(|word| word.0.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Hello",
            "everyone,",
            "welcome",
            "to",
            "the",
            "show.",
            "Today",
            "we",
            "talk",
            "about",
            "pricing.",
            "pricing",
            "matters."
        ]
    );
    assert_eq!(words[2], ("welcome".into(), 2.0, 2.5, "c1_2".into()));
    assert_eq!(words[11], ("pricing".into(), 4.7, 4.9, "c2_2".into()));
    let (_, answer) = run(&dir, &["words", "project.json", "--find", "um"]);
    assert_eq!(answer["matches"], json!([]));
}

/// Runs `dukcut …` (no `--json`) in `dir`: exit code, stdout and stderr.
fn plain(dir: &Path, arguments: &[&str]) -> (i32, String, String) {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .current_dir(dir)
        .env("DUKCUT_LOG", "off")
        .args(arguments)
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn words_cut_prints_the_edit_that_removes_the_matches() {
    let dir = linked("words-cut");
    let (code, stdout, stderr) = plain(
        &dir,
        &[
            "words",
            "project.json",
            "--find",
            "um",
            "--find",
            "uh",
            "--cut",
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    // One line, one op: um (2.0–2.3) with the 0.3 s after it, shorter than
    // the 0.4 s before; Uh (5.3–5.45) with the 0.05 s after it.
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let op: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(
        op,
        json!({"op": "cut_ranges", "ranges": [[2.0, 2.6], [5.3, 5.5]]})
    );
    assert!(stderr.contains("2 matches"), "{stderr}");
    assert!(stderr.contains("0.800s"), "{stderr}");

    // --json: the matches, each with its cut, and the op.
    let (code, answer) = run(
        &dir,
        &[
            "words",
            "project.json",
            "--find",
            "um",
            "--find",
            "uh",
            "--cut",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["op"], op);
    assert_eq!(answer["removed"], json!(0.8));
    assert_eq!(answer["matches"][0]["cut"], json!([2.0, 2.6]));
    assert_eq!(answer["matches"][1]["cut"], json!([5.3, 5.5]));
    // Without --cut the matches carry their cut too, and no op.
    let (_, listed) = run(&dir, &["words", "project.json", "--find", "um"]);
    assert_eq!(listed["matches"][0]["cut"], json!([2.0, 2.6]));
    assert_eq!(listed["op"], Value::Null);

    // --pad keeps air next to the words that stay: 0.1 s before "welcome".
    let (_, padded) = run(
        &dir,
        &[
            "words",
            "project.json",
            "--find",
            "um",
            "--cut",
            "--pad",
            "0.1",
        ],
    );
    assert_eq!(padded["op"]["ranges"], json!([[2.0, 2.5]]));
    // --range keeps the matches within it.
    let (_, ranged) = run(
        &dir,
        &[
            "words",
            "project.json",
            "--find",
            "um",
            "--find",
            "uh",
            "--cut",
            "--range",
            "4:6",
        ],
    );
    assert_eq!(ranged["op"]["ranges"], json!([[5.3, 5.5]]));
    let (_, clipped) = run(
        &dir,
        &[
            "words",
            "project.json",
            "--fillers",
            "--cut",
            "--clip",
            "c1",
        ],
    );
    assert_eq!(clipped["op"]["ranges"], json!([[2.0, 2.6]]));

    // Given to edit, it removes them and shortens the timeline by as much.
    // 6 s at 30 fps, less 0.8 s.
    let edited = ok(&dir, &["edit", "project.json", stdout.trim()]);
    assert_eq!(edited["summary"]["frames"], json!(180 - 24));
    let (code, answer) = run(
        &dir,
        &["words", "project.json", "--find", "um", "--find", "uh"],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["matches"], json!([]));
    let texts: Vec<String> = said(&ok(&dir, &["words", "project.json"]))
        .into_iter()
        .map(|word| word.0)
        .collect();
    assert_eq!(texts.len(), 13);
    assert!(!texts.iter().any(|text| text == "um" || text == "Uh,"));

    // Nothing left to cut: an error, and no op on stdout.
    let (code, stdout, stderr) = plain(&dir, &["words", "project.json", "--find", "um", "--cut"]);
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert!(stderr.contains("nothing to cut"), "{stderr}");
    let (code, answer) = run(&dir, &["words", "project.json", "--cut"]);
    assert_eq!(code, 2, "{answer}");
}

#[test]
fn words_fillers_finds_hesitations_however_they_are_spelled() {
    let dir = linked("words-fillers");
    // The transcript with the fillers written as recognizers write them.
    let file = dir.join("talk.wav.transcript.json");
    let mut transcript: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    transcript["segments"][0]["words"][2]["text"] = json!("Um,");
    transcript["segments"][1]["words"][5]["text"] = json!("uhh");
    std::fs::write(&file, transcript.to_string()).unwrap();
    let answer = ok(&dir, &["words", "project.json", "--fillers"]);
    let found: Vec<(&str, &str)> = answer["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["phrase"].as_str().unwrap(), m["text"].as_str().unwrap()))
        .collect();
    assert_eq!(found, [("um", "Um,"), ("uh", "uhh")]);
    assert_eq!(answer["notes"], json!([]));
    // With --find, the same word found twice is one match.
    let answer = ok(
        &dir,
        &[
            "words",
            "project.json",
            "--fillers",
            "--find",
            "um",
            "--find",
            "pricing matters",
        ],
    );
    assert_eq!(answer["matches"].as_array().unwrap().len(), 3);
    let (code, stdout, _) = plain(&dir, &["words", "project.json", "--fillers", "--cut"]);
    assert_eq!(code, 0);
    let op: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(op["ranges"], json!([[2.0, 2.6], [5.3, 5.5]]));

    // A transcript without a language: the neutral list, said in a note.
    transcript.as_object_mut().unwrap().remove("language");
    std::fs::write(&file, transcript.to_string()).unwrap();
    let answer = ok(&dir, &["words", "project.json", "--fillers"]);
    assert_eq!(answer["matches"].as_array().unwrap().len(), 2);
    assert!(
        answer["notes"][0]
            .as_str()
            .unwrap()
            .contains("names no language"),
        "{answer}"
    );
}

#[test]
fn correct_rewrites_the_transcript_that_words_reads() {
    let dir = linked("correct-replace");
    let file = dir.join("talk.wav.transcript.json");
    let before = std::fs::read(&file).unwrap();
    // The media file stands for the transcript beside it.
    let arguments = [
        "correct",
        "talk.wav",
        "--replace",
        "um=",
        "--replace",
        "UH pricing=Pricing",
        "--replace",
        "welcome=welcome back",
        "--replace",
        "nothing said=x",
    ];
    let mut dry = arguments.to_vec();
    dry.push("--dry-run");
    let (code, answer) = run(&dir, &dry);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["saved"], json!(false));
    assert_eq!(answer["replacements"], json!(3));
    assert_eq!(std::fs::read(&file).unwrap(), before);

    let (code, answer) = run(&dir, &arguments);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["file"], json!("talk.wav.transcript.json"));
    assert_eq!(answer["saved"], json!(true));
    let counts: Vec<u64> = answer["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule["count"].as_u64().unwrap())
        .collect();
    assert_eq!(counts, [1, 1, 1, 0]);
    assert_eq!(
        answer["changes"],
        json!([
            {"rule": 0, "start": 2.0, "end": 2.3, "from": "um", "to": ""},
            {"rule": 1, "start": 12.6, "end": 13.4, "from": "Uh, pricing", "to": "Pricing"},
            {"rule": 2, "start": 2.6, "end": 3.1, "from": "welcome", "to": "welcome back"}
        ])
    );
    assert!(answer["notes"][0].as_str().unwrap().contains("subtitles"));
    assert_ne!(std::fs::read(&file).unwrap(), before);

    let (_, answer) = run(&dir, &["words", "project.json"]);
    let words = said(&answer);
    let texts: Vec<&str> = words.iter().map(|word| word.0.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Hello",
            "everyone,",
            "welcome",
            "back",
            "to",
            "the",
            "show.",
            "Today",
            "we",
            "talk",
            "about",
            "pricing.",
            "Pricing",
            "matters."
        ]
    );
    // From the start of "Uh," to the end of "pricing", through c2's speed.
    assert_eq!(words[12], ("Pricing".into(), 5.3, 5.7, "c2".into()));

    let printed = text(&dir, &["correct", "talk.wav", "--replace", "show=show"]);
    assert!(
        printed.starts_with("     3.400  show. -> show.\n"),
        "{printed}"
    );
    assert!(printed.contains("corrected  talk.wav.transcript.json  1 replacement\n"));
    let printed = text(&dir, &["correct", "talk.wav", "--replace", "gone=x"]);
    assert!(printed.contains("not found  \"gone\""), "{printed}");
}

#[test]
fn correct_refuses_a_malformed_rule_and_lists_unsure_words() {
    let dir = linked("correct-unsure");
    let file = dir.join("talk.wav.transcript.json");
    let before = std::fs::read(&file).unwrap();
    for rule in ["maljugada", "=x", " ,=x"] {
        let (code, answer) = run(&dir, &["correct", "talk.wav", "--replace", rule]);
        assert_eq!(code, 2, "{rule}: {answer}");
        assert_eq!(answer["issues"][0]["code"], json!("invalid_argument"));
    }
    assert_eq!(std::fs::read(&file).unwrap(), before);

    let (code, answer) = run(
        &dir,
        &["correct", "talk.wav.transcript.json", "--unsure", "0.7"],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["rated"], json!(15));
    assert_eq!(
        answer["words"],
        json!([
            {"text": "um", "start": 2.0, "end": 2.3, "probability": 0.6,
             "before": "Hello everyone,", "after": "welcome to the"},
            {"text": "Uh,", "start": 12.6, "end": 12.9, "probability": 0.5,
             "before": "talk about pricing.", "after": "pricing matters."}
        ])
    );
    // 0.5 by default, and only words under it.
    let printed = text(&dir, &["correct", "talk.wav", "--unsure"]);
    assert_eq!(printed, "no word under 0.5, of 15\n");
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn subtitles_come_from_the_words_on_the_timeline() {
    let dir = linked("subtitles-transcript");
    run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "cut_ranges", "ranges": [[2.0, 2.6]]}"#,
        ],
    );
    let (code, answer) = run(&dir, &["subtitles", "project.json", "--dry-run"]);
    assert_eq!(code, 0, "{answer}");
    let (code, answer) = run(&dir, &["subtitles", "project.json"]);
    assert_eq!(code, 0, "{answer}");
    let project: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    let subs = project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["id"] == "subs")
        .unwrap();
    let cues: Vec<(&str, f64)> = subs["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|clip| {
            (
                clip["text"]["content"].as_str().unwrap(),
                clip["start"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        cues,
        [
            ("Hello everyone, welcome to the show.", 0.5),
            ("Today we talk about pricing.", 3.5),
            ("Uh, pricing matters.", 4.7)
        ]
    );

    // A transcript file is placed as it is, like an .srt.
    let dir = linked("subtitles-file");
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "talk.wav.transcript.json",
            "--max-words",
            "3",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let project: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    let first = &project["tracks"][1]["clips"][0];
    assert_eq!(first["text"]["content"], json!("Hello everyone, um"));
    assert_eq!(first["start"], json!(0.5));
    // Another tool's JSON must be converted first.
    let (code, answer) = run(&dir, &["subtitles", "project.json", "said.json"]);
    assert_eq!(code, 1);
    assert!(answer["error"].as_str().unwrap().contains("--import"));
}

#[test]
fn subtitles_do_not_lengthen_the_timeline() {
    // The timeline ends at 6 s; "pricing matters." ends there, and its
    // caption would last 0.8 s at least, past the end.
    let dir = linked("subtitles-end");
    let (_, before) = run(&dir, &["edit", "project.json", "[]", "--dry-run"]);
    let frames = before["summary"]["frames"].clone();
    assert_eq!(frames, json!(180));
    let (code, answer) = run(&dir, &["subtitles", "project.json", "--max-words", "2"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["summary"]["frames"], frames, "{answer}");
    let notes = answer["notes"].to_string();
    assert!(
        notes.contains("cut short") && notes.contains("6.000s"),
        "{notes}"
    );
    let project: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    let last = project["tracks"][1]["clips"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let end = last["start"].as_f64().unwrap() + last["duration"].as_f64().unwrap();
    assert!(end <= 6.0 + 1e-9, "{last}");

    // From a file, a caption that starts after the end is left out.
    let dir = linked("subtitles-end-file");
    std::fs::write(
        dir.join("late.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nEarly\n\n2\n00:00:05,500 --> 00:00:07,000\nLate\n\n3\n00:00:06,500 --> 00:00:07,000\nAfter\n",
    )
    .unwrap();
    let (code, answer) = run(&dir, &["subtitles", "project.json", "late.srt"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["summary"]["frames"], frames, "{answer}");
    assert_eq!(answer["summary"]["clips"], json!(4), "{answer}");
    let notes = answer["notes"].to_string();
    assert!(
        notes.contains("1 caption(s) cut short and 1 left out"),
        "{notes}"
    );
}

/// Every file under `dir`, with its bytes: to tell that nothing changed.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => found.extend(files(&path)),
            false => found.push((path.clone(), std::fs::read(&path).unwrap())),
        }
    }
    found.sort();
    found
}

#[test]
fn subtitles_export_the_cues_of_the_edited_timeline() {
    use dukcut_core::srt;
    let dir = linked("subtitles-export");
    let (code, answer) = run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "cut_ranges", "ranges": [[2.0, 2.6]]}"#,
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let before = files(&dir);
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--export",
            "talk.srt",
            "--upper",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["output"], json!("talk.srt"));
    assert_eq!(answer["format"], json!("srt"));
    assert_eq!(answer["cues"], json!(3));
    // The timeline, cut, ends at 5.4 s; so does the last cue.
    assert_eq!(answer["end"], json!(5.4));
    let written = std::fs::read_to_string(dir.join("talk.srt")).unwrap();
    assert!(
        written.starts_with("1\n00:00:00,500 --> 00:00:"),
        "{written}"
    );
    // Times follow the cut timeline, not the source.
    let cues = srt::parse(&written).unwrap();
    let shown: Vec<(&str, f64)> = cues.iter().map(|c| (c.text.as_str(), c.start)).collect();
    assert_eq!(
        shown,
        [
            ("HELLO EVERYONE, WELCOME TO THE SHOW.", 0.5),
            ("TODAY WE TALK ABOUT PRICING.", 3.5),
            ("UH, PRICING MATTERS.", 4.7)
        ]
    );
    assert!(cues.windows(2).all(|pair| pair[0].end <= pair[1].start));
    // The project and its history are as they were: only the file is new.
    let mut after = files(&dir);
    after.retain(|(path, _)| !path.ends_with("talk.srt"));
    assert_eq!(after, before);

    // The captions the same flags add are the same cues, and a track of
    // them exports as it shows them, here after one is corrected by hand.
    let (code, answer) = run(&dir, &["subtitles", "project.json", "--upper"]);
    assert_eq!(code, 0, "{answer}");
    let (code, answer) = run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "set", "clip": "subs_3", "fields": {"text.content": "Pricing matters."}}"#,
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--export",
            "subs.vtt",
            "--from",
            "subs",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["format"], json!("vtt"));
    let written = std::fs::read_to_string(dir.join("subs.vtt")).unwrap();
    assert!(
        written.starts_with("WEBVTT\n\n00:00:00.500 --> "),
        "{written}"
    );
    let mut expected = cues.clone();
    expected[2].text = "Pricing matters.".into();
    assert_eq!(srt::parse_vtt(&written).unwrap(), expected);

    // Within a range, times start at its start.
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--export",
            "part.srt",
            "--from",
            "subs",
            "--range",
            "4:6",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let part = srt::parse(&std::fs::read_to_string(dir.join("part.srt")).unwrap()).unwrap();
    assert_eq!(part[0].start, 0.0);
    assert_eq!(part[0].text, "TODAY WE TALK ABOUT PRICING.");
    assert_eq!(part[1].start, 0.7);

    // A track without text clips, an unknown one, another kind of file.
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--export",
            "x.srt",
            "--from",
            "a",
        ],
    );
    assert_eq!(code, 2, "{answer}");
    assert_eq!(
        answer["issues"][0]["hint"],
        json!("tracks with text clips: subs")
    );
    let (code, _) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--export",
            "x.srt",
            "--from",
            "b",
        ],
    );
    assert_eq!(code, 2);
    let (code, answer) = run(&dir, &["subtitles", "project.json", "--export", "x.txt"]);
    assert_eq!(code, 2);
    assert!(
        answer.to_string().contains(".srt, .vtt or .json"),
        "{answer}"
    );
    assert!(!dir.join("x.srt").exists() && !dir.join("x.txt").exists());
}

#[test]
fn subtitles_are_styled_by_flags_and_restyled_in_one_edit() {
    let dir = linked("subtitles-styled");
    std::fs::write(dir.join("Anton.ttf"), "a font").unwrap();
    std::fs::write(dir.join("Other.ttf"), "another font").unwrap();
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--words",
            "--style",
            "pop",
            "--max-words",
            "3",
            "--font",
            "Anton.ttf",
            "--color",
            "#ffff00",
            "--outline",
            "0.12",
            "--outline-color",
            "#112233",
            "--upper",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let clips = |dir: &Path| -> Vec<Value> {
        let project: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap())
                .unwrap();
        project["tracks"][1]["clips"].as_array().unwrap().clone()
    };
    let first = clips(&dir)[0]["text"].clone();
    assert_eq!(first["font"], json!("Anton.ttf"));
    assert_eq!(first["color"], json!("#ffff00"));
    assert_eq!(first["outline"], json!(0.12));
    assert_eq!(first["outline_color"], json!("#112233"));
    let words: Vec<&str> = first["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word["text"].as_str().unwrap())
        .collect();
    assert_eq!(words, ["HELLO", "EVERYONE,", "UM"]);

    // Every caption of the track restyled with one operation, each keeping
    // its words.
    let (code, answer) = run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "set", "track": "subs", "fields": {"text.font": "Other.ttf", "text.karaoke.active_scale": 1.2}}"#,
        ],
    );
    assert_eq!(code, 0, "{answer}");
    let after = clips(&dir);
    assert!(after.len() > 3);
    for clip in &after {
        assert_eq!(clip["text"]["font"], json!("Other.ttf"), "{clip}");
        assert_eq!(
            clip["text"]["karaoke"]["active_scale"],
            json!(1.2),
            "{clip}"
        );
        assert_eq!(clip["text"]["karaoke"]["entrance"], json!("pop"), "{clip}");
        assert_eq!(clip["text"]["outline"], json!(0.12), "{clip}");
    }
    assert_eq!(after[0]["text"]["words"], first["words"]);

    // A bad color is named by its flag.
    let (code, answer) = run(&dir, &["subtitles", "project.json", "--color", "yellowish"]);
    assert_eq!(code, 1);
    assert!(
        answer["error"].as_str().unwrap().contains("--color"),
        "{answer}"
    );
}

#[test]
fn subtitles_with_words_time_each_word_where_the_timeline_says_it() {
    let dir = linked("subtitles-words");
    run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "cut_ranges", "ranges": [[2.0, 2.6]]}"#,
        ],
    );
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--words",
            "--style",
            "pop",
            "--max-words",
            "3",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    // Measured times (no note about guesses); the last caption ends with
    // the timeline.
    assert_eq!(
        answer["notes"],
        json!(["1 caption(s) cut short to end with the timeline at 5.400s"])
    );
    let project: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    let clips = project["tracks"][1]["clips"].as_array().unwrap();
    assert_eq!(
        clips[0]["text"]["karaoke"],
        json!({"entrance": "pop", "active_scale": 1.1})
    );
    assert!(
        clips[0]["text"].get("content").is_none(),
        "the words are the text"
    );
    // Every word lands, in clip seconds, where `words` says it is said.
    let mut placed = Vec::new();
    for clip in clips {
        let (start, duration) = (
            clip["start"].as_f64().unwrap(),
            clip["duration"].as_f64().unwrap(),
        );
        let words = clip["text"]["words"].as_array().unwrap();
        assert!((1..=3).contains(&words.len()), "{clip}");
        for word in words {
            let (from, to) = (
                word["start"].as_f64().unwrap(),
                word["end"].as_f64().unwrap(),
            );
            assert!(0.0 <= from && from < duration && from <= to, "{clip}");
            placed.push((
                word["text"].as_str().unwrap().to_string(),
                ((start + from) * 1000.0).round() / 1000.0,
                ((start + to) * 1000.0).round() / 1000.0,
            ));
        }
    }
    let (_, answer) = run(&dir, &["words", "project.json"]);
    let expected: Vec<(String, f64, f64)> = said(&answer)
        .into_iter()
        .map(|(text, start, end, _)| (text, start, end))
        .collect();
    assert_eq!(placed, expected);
    assert_eq!(
        placed[2],
        ("welcome".to_string(), 2.0, 2.5),
        "after the cut"
    );
    // The result renders and checks.
    let (code, answer) = run(&dir, &["validate", "project.json"]);
    assert_eq!(code, 0, "{answer}");

    // Words with guessed times still work, and the answer says so.
    let dir = workspace("subtitles-estimated");
    write_wav(&dir.join("talk.wav"));
    std::fs::write(
        dir.join("talk.srt"),
        "1\n00:00:01,000 --> 00:00:03,000\nGood morning everyone\n",
    )
    .unwrap();
    std::fs::write(dir.join("project.json"), PROJECT).unwrap();
    let (code, answer) = run(&dir, &["transcribe", "talk.wav", "--import", "talk.srt"]);
    assert_eq!(code, 0, "{answer}");
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "talk.wav.transcript.json",
            "--words",
        ],
    );
    assert_eq!(code, 0, "{answer}");
    assert!(
        answer["notes"][0]
            .as_str()
            .unwrap()
            .contains("3 of the words have estimated times")
    );
    let project: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    assert_eq!(
        project["tracks"][1]["clips"][0]["text"]["karaoke"],
        json!({})
    );
    // An .srt has no word times to give.
    let (code, answer) = run(&dir, &["subtitles", "project.json", "talk.srt", "--words"]);
    assert_eq!(code, 1);
    assert!(
        answer["error"].as_str().unwrap().contains("no word times"),
        "{answer}"
    );
}

#[test]
fn a_bad_transcript_link_is_reported_where_it_is() {
    let dir = linked("transcript-link");
    let (code, answer) = run(
        &dir,
        &[
            "edit",
            "project.json",
            r#"{"op": "set_asset", "id": "talk", "fields": {"transcript": "gone.json"}}"#,
        ],
    );
    assert_eq!(code, 2);
    assert_eq!(answer["issues"][0]["code"], json!("transcript_unreadable"));
    assert_eq!(
        answer["issues"][0]["path"],
        json!("/assets/talk/transcript")
    );

    std::fs::write(
        dir.join("talk.wav.transcript.json"),
        r#"{"version": 1, "segments": [{"start": 1}]}"#,
    )
    .unwrap();
    let (code, answer) = run(&dir, &["validate", "project.json"]);
    assert_eq!(code, 2);
    assert_eq!(answer["issues"][0]["code"], json!("invalid_transcript"));
    assert!(
        answer["issues"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("--import")
    );

    // Without any transcript, `words` says how to link one.
    let dir = workspace("transcript-none");
    write_wav(&dir.join("talk.wav"));
    std::fs::write(dir.join("project.json"), PROJECT).unwrap();
    let (code, answer) = run(&dir, &["words", "project.json"]);
    assert_eq!(code, 2);
    assert_eq!(answer["issues"][0]["code"], json!("no_transcript"));
}

#[test]
fn the_transcript_schema_is_printed() {
    let dir = workspace("transcript-schema");
    let (code, schema) = run(&dir, &["schema", "--transcript"]);
    assert_eq!(code, 0);
    assert_eq!(schema["title"], json!("Transcript"));
    assert!(schema["properties"]["segments"].is_object());
}

/// Speech recognition for real, in builds with the `whisper` feature, when
/// `DUKCUT_WHISPER_MODEL` names a model and `DUKCUT_WHISPER_SAMPLE`
/// whisper.cpp's `samples/jfk.wav`; skipped otherwise.
#[cfg(feature = "whisper")]
#[test]
fn whisper_writes_down_the_jfk_sample() {
    let (Some(_), Some(sample)) = (
        std::env::var_os("DUKCUT_WHISPER_MODEL"),
        std::env::var_os("DUKCUT_WHISPER_SAMPLE"),
    ) else {
        eprintln!("skipped: set DUKCUT_WHISPER_MODEL and DUKCUT_WHISPER_SAMPLE");
        return;
    };
    let dir = workspace("whisper-jfk");
    std::fs::copy(sample, dir.join("jfk.wav")).unwrap();
    let (code, answer) = run(&dir, &["transcribe", "jfk.wav"]);
    assert_eq!(code, 0, "{answer}");
    let transcript: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("jfk.wav.transcript.json")).unwrap(),
    )
    .unwrap();
    let words: Vec<(String, f64, f64)> = transcript["segments"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|segment| segment["words"].as_array().unwrap().clone())
        .map(|word| {
            (
                word["text"].as_str().unwrap().to_lowercase(),
                word["start"].as_f64().unwrap(),
                word["end"].as_f64().unwrap(),
            )
        })
        .collect();
    let text: Vec<&str> = words
        .iter()
        .map(|word| word.0.trim_matches([',', '.']))
        .collect();
    assert!(
        text.join(" ")
            .contains("ask not what your country can do for you"),
        "{text:?}"
    );
    assert!(
        words.windows(2).all(|pair| pair[0].1 <= pair[1].1),
        "in order"
    );
    // Speech starts at 0.33 s, and "ask" follows a pause from 2.3 to 3.3 s.
    assert!((0.2..0.8).contains(&words[0].1), "{:?}", words[0]);
    let ask = words.iter().find(|word| word.0 == "ask").unwrap();
    assert!((3.0..3.6).contains(&ask.1), "{ask:?}");
}

#[test]
fn subtitles_can_use_a_style_and_carry_only_the_flags_given() {
    let dir = linked("subtitles-style");
    ok(
        &dir,
        &[
            "edit",
            "project.json",
            r##"{"op": "add_style", "id": "caption", "fields": {"size": 0.07, "outline": 0.14, "karaoke": {"entrance": "pop", "active_color": "#00ff00"}}}"##,
        ],
    );
    // A style no clip uses yet is noted by check.
    let answer = ok(&dir, &["check", "project.json", "--only", "unused_style"]);
    assert!(
        answer.to_string().contains("style caption is not used"),
        "{answer}"
    );

    // An unknown style fails before anything is written.
    let before = std::fs::read_to_string(dir.join("project.json")).unwrap();
    let (code, answer) = run(&dir, &["subtitles", "project.json", "--use", "nope"]);
    assert_eq!(code, 2, "{answer}");
    assert!(answer.to_string().contains("caption"), "{answer}");
    assert_eq!(
        std::fs::read_to_string(dir.join("project.json")).unwrap(),
        before
    );

    let clips = |track: &str| -> Vec<Value> {
        let project: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap())
                .unwrap();
        let found = project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|found| found["id"] == track)
            .unwrap();
        found["clips"].as_array().unwrap().clone()
    };
    ok(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--use",
            "caption",
            "--words",
            "--color",
            "#ff0000",
        ],
    );
    for clip in clips("subs") {
        let text = clip["text"].as_object().unwrap();
        assert_eq!(text["style"], json!("caption"));
        assert_eq!(
            text["color"],
            json!("#ff0000"),
            "a flag given is the clip's own"
        );
        for field in ["size", "outline", "background", "karaoke"] {
            assert!(!text.contains_key(field), "{field} is the style's: {clip}");
        }
    }
    // Explicit flags win; --style gives the clips a karaoke of their own.
    ok(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--use",
            "caption",
            "--track",
            "big",
            "--size",
            "0.09",
            "--words",
            "--style",
            "pill",
        ],
    );
    let first = &clips("big")[0]["text"];
    assert_eq!(first["size"], json!(0.09));
    assert_eq!(first["karaoke"]["active_background"], json!("#7c3aed"));
    // The style is used now; the captions resolve and render with it.
    let answer = ok(&dir, &["check", "project.json", "--only", "unused_style"]);
    assert!(!answer.to_string().contains("not used"), "{answer}");
}
