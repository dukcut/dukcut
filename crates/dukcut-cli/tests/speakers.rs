//! Who speaks, and subtitles in another language, run as a caller would
//! run them: per-person transcripts merged, speakers labelled by hand or
//! by channel, dialogues, captions and subtitle files per speaker, and the
//! round trip of a translation through a cue file with its checks.

mod common;

use std::path::{Path, PathBuf};

use common::{ok, run, text, workspace};
use serde_json::{Value, json};

/// `seconds` of near silence as a 16 kHz mono WAV file.
fn silence(path: &Path, seconds: u32) {
    let samples: Vec<i16> = (0..16_000 * seconds)
        .map(|i| ((i % 7) as i16 - 3) * 4)
        .collect();
    common::write_wav(path, 16_000, 1, &samples);
}

fn word(text: &str, start: f64, end: f64, probability: f64) -> Value {
    json!({"text": text, "start": start, "end": end, "probability": probability})
}

/// A transcript of segments, each a list of words.
fn transcript(segments: &[Vec<Value>]) -> String {
    let segments: Vec<Value> = segments
        .iter()
        .map(|words| {
            let text: Vec<&str> = words.iter().map(|w| w["text"].as_str().unwrap()).collect();
            json!({"start": words[0]["start"], "end": words[words.len() - 1]["end"],
                   "text": text.join(" "), "words": words})
        })
        .collect();
    serde_json::to_string_pretty(&json!({"version": 1, "language": "en", "segments": segments}))
        .unwrap()
}

/// A project playing `talk.wav` for 6 s, its transcript `transcript`.
fn project(dir: &Path, transcript: &str) -> PathBuf {
    silence(&dir.join("talk.wav"), 6);
    std::fs::write(
        dir.join("project.json"),
        json!({"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
               "assets": {"talk": {"path": "talk.wav", "transcript": transcript}},
               "styles": {"host": {"color": "#ffd166"}},
               "tracks": [{"id": "a", "kind": "audio", "clips": [
                   {"id": "c1", "asset": "talk", "start": 0, "duration": 6}]}]})
        .to_string(),
    )
    .unwrap();
    dir.join("project.json")
}

fn texts(answer: &Value, list: &str, field: &str) -> Vec<String> {
    answer[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[field].as_str().unwrap_or("-").to_string())
        .collect()
}

#[test]
fn two_microphones_merge_into_a_dialogue_with_captions_per_speaker() {
    let dir = workspace("speakers-merge");
    // Ana's microphone also picks up Ben's "Sure", faintly.
    std::fs::write(
        dir.join("ana.json"),
        transcript(&[
            vec![word("So,", 0.0, 0.3, 0.95), word("ready?", 0.4, 0.8, 0.9)],
            vec![word("Sure.", 1.0, 1.3, 0.4), word("Great.", 3.0, 3.4, 0.9)],
        ]),
    )
    .unwrap();
    // Ben's recording started half a second later.
    std::fs::write(
        dir.join("ben.json"),
        transcript(&[vec![
            word("Sure.", 0.55, 0.85, 0.97),
            word("Let's", 1.0, 1.2, 0.9),
            word("go.", 1.2, 1.5, 0.9),
        ]]),
    )
    .unwrap();
    let merge = [
        "transcripts",
        "merge",
        "ana.json",
        "ben.json",
        "--speaker",
        "ana",
        "--speaker",
        "ben",
        "--offset",
        "ben=0.5",
        "-o",
        "both.json",
    ];
    let answer = ok(&dir, &merge);
    assert_eq!(answer["words"], json!({"ana": 3, "ben": 3}));
    assert_eq!(
        answer["bleed"],
        json!([{"start": 1.0, "end": 1.3, "text": "Sure.", "kept": "ben", "dropped": "ana"}])
    );
    let answer = ok(
        &dir,
        &[
            "correct",
            "both.json",
            "--name",
            "ana=Ana",
            "--name",
            "ben=Ben Ortiz",
        ],
    );
    assert_eq!(
        answer["speakers"]["ben"],
        json!({"name": "Ben Ortiz", "words": 3, "unsure": 0})
    );
    project(&dir, "both.json");

    // A dialogue, turn by turn, as an agent reads it.
    let answer = ok(&dir, &["words", "project.json", "--dialogue"]);
    assert_eq!(texts(&answer, "turns", "name"), ["Ana", "Ben Ortiz", "Ana"]);
    assert_eq!(
        texts(&answer, "turns", "text"),
        ["So, ready?", "Sure. Let's go.", "Great."]
    );
    assert_eq!(texts(&answer, "words", "speaker")[2], "ben");
    assert_eq!(
        text(&dir, &["words", "project.json", "--dialogue"]),
        "Ana 0:00  So, ready?\n\nBen Ortiz 0:01  Sure. Let's go.\n\nAna 0:03  Great.\n"
    );
    // What one person says, by id or by name.
    let answer = ok(
        &dir,
        &[
            "words",
            "project.json",
            "--speaker",
            "Ben Ortiz",
            "--find",
            "go",
        ],
    );
    assert_eq!(texts(&answer, "matches", "text"), ["go."]);
    let answer = ok(
        &dir,
        &[
            "words",
            "project.json",
            "--speaker",
            "ana",
            "--find",
            "sure",
        ],
    );
    assert_eq!(answer["matches"], json!([]));

    // Ben speaks 0.2 s after Ana, but a cue never holds two speakers.
    ok(&dir, &["subtitles", "project.json", "--export", "both.srt"]);
    ok(&dir, &["subtitles", "project.json", "--export", "both.vtt"]);
    assert_eq!(
        std::fs::read_to_string(dir.join("both.srt")).unwrap(),
        "1\n00:00:00,000 --> 00:00:00,800\nANA: So, ready?\n\n2\n00:00:01,050 --> 00:00:01,500\nBEN ORTIZ: Sure.\n\n3\n00:00:01,500 --> 00:00:02,300\nBEN ORTIZ: Let's go.\n\n4\n00:00:03,000 --> 00:00:03,800\nANA: Great.\n\n"
    );
    let vtt = std::fs::read_to_string(dir.join("both.vtt")).unwrap();
    assert!(vtt.contains("\n<v Ben Ortiz>Let's go.\n"), "{vtt}");

    // Captions styled per speaker and named; and a subtitle file read
    // back keeps its speakers, so its captions are styled the same way.
    for file in ["", "both.vtt", "both.srt"] {
        let mut arguments = vec![
            "subtitles",
            "project.json",
            "--use-speaker",
            "ana=host",
            "--names",
        ];
        if !file.is_empty() {
            arguments.insert(2, file);
        }
        ok(&dir, &arguments);
        let project: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap())
                .unwrap();
        let clips = project["tracks"][1]["clips"].as_array().unwrap();
        let shown: Vec<(&str, &str)> = clips
            .iter()
            .map(|clip| {
                (
                    clip["text"]["content"].as_str().unwrap(),
                    clip["text"]["style"].as_str().unwrap_or("-"),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("ANA: So, ready?", "host"),
                ("BEN ORTIZ: Sure.", "-"),
                ("BEN ORTIZ: Let's go.", "-"),
                ("ANA: Great.", "host")
            ],
            "from {file:?}"
        );
        ok(&dir, &["undo", "project.json"]);
    }
    let (code, answer) = run(
        &dir,
        &["subtitles", "project.json", "--use-speaker", "ana=nope"],
    );
    assert_eq!(
        (code, &answer["issues"][0]["code"]),
        (2, &json!("unknown_style"))
    );
}

#[test]
fn speakers_are_labelled_by_hand_renamed_and_told_apart_by_channel() {
    let dir = workspace("speakers-label");
    let said = transcript(&[vec![
        word("Hi", 0.0, 0.4, 0.9),
        word("Ben.", 0.5, 0.9, 0.9),
        word("Hello", 1.2, 1.6, 0.9),
        word("Ana,", 1.7, 2.0, 0.9),
        word("welcome.", 2.1, 2.6, 0.9),
    ]]);
    std::fs::write(dir.join("t.json"), &said).unwrap();
    ok(&dir, &["correct", "t.json", "--speaker", "S1"]);
    // A dry run says what it would do and writes nothing.
    let before = std::fs::read(dir.join("t.json")).unwrap();
    let answer = ok(
        &dir,
        &[
            "correct",
            "t.json",
            "--speaker",
            "S2",
            "--range",
            "1:2.05",
            "--dry-run",
        ],
    );
    assert_eq!(
        (answer["labelled"].clone(), answer["saved"].clone()),
        (json!(2), json!(false))
    );
    assert_eq!(std::fs::read(dir.join("t.json")).unwrap(), before);
    ok(
        &dir,
        &["correct", "t.json", "--speaker", "S2", "--range", "1:2.05"],
    );
    let answer = ok(
        &dir,
        &["correct", "t.json", "--speaker", "S2", "--find", "welcome"],
    );
    assert_eq!(answer["segments"], json!(3));
    let answer = ok(
        &dir,
        &[
            "correct", "t.json", "--rename", "S1=ana", "--rename", "S2=ben",
        ],
    );
    assert_eq!(answer["renamed"], json!(3));
    let made: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("t.json")).unwrap()).unwrap();
    let turns: Vec<(&str, &str)> = made["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["speaker"].as_str().unwrap(), s["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        turns,
        [
            ("ana", "Hi Ben."),
            ("ben", "Hello Ana,"),
            ("ben", "welcome.")
        ]
    );
    let (code, answer) = run(&dir, &["correct", "t.json", "--rename", "S9=x"]);
    assert_eq!(code, 2);
    assert!(
        answer["issues"][0]["message"]
            .as_str()
            .unwrap()
            .contains("speakers: ana, ben")
    );

    // Two lavalier mics, left and right: Ana is louder on the left, then
    // Ben on the right, then both at once, about as loud.
    let rate = 16_000;
    let samples: Vec<i16> = (0..rate * 3)
        .flat_map(|i| {
            let t = i as f64 / rate as f64;
            let tone = (2.0 * std::f64::consts::PI * 220.0 * t).sin();
            let (left, right) = match t {
                t if t < 1.0 => (0.3, 0.01),
                t if t < 2.0 => (0.01, 0.3),
                _ => (0.3, 0.25),
            };
            [
                (tone * left * 32767.0) as i16,
                (tone * right * 32767.0) as i16,
            ]
        })
        .collect();
    common::write_wav(&dir.join("lavs.wav"), rate, 2, &samples);
    std::fs::write(dir.join("lavs.wav.transcript.json"), &said).unwrap();
    let answer = ok(&dir, &["correct", "lavs.wav", "--by-channel", "ana,ben"]);
    assert_eq!(
        answer["speakers"],
        json!({"ana": {"words": 3, "unsure": 1}, "ben": {"words": 2, "unsure": 0}})
    );
    assert_eq!(texts(&answer, "unsure", "text"), ["welcome."]);
    // Measured once, then read back.
    assert!(dir.join(".dukcut/analysis").is_dir());
    let (code, answer) = run(&dir, &["correct", "t.json", "--by-channel", "ana,ben"]);
    assert_eq!(code, 2, "{answer}");
}

#[test]
fn a_translation_round_trips_through_a_cue_file_and_is_checked() {
    let dir = workspace("speakers-translate");
    let said = transcript(&[
        vec![
            word("We", 0.5, 0.7, 0.9),
            word("sold", 0.7, 1.0, 0.9),
            word("1,500.", 1.0, 1.8, 0.9),
        ],
        vec![
            word("That", 3.0, 3.2, 0.9),
            word("is", 3.2, 3.3, 0.9),
            word("a", 3.3, 3.4, 0.9),
            word("lot.", 3.4, 3.9, 0.9),
        ],
    ]);
    std::fs::write(dir.join("talk.json"), &said).unwrap();
    project(&dir, "talk.json");
    // Without speakers, transcripts and subtitle files are as they were.
    ok(&dir, &["correct", "talk.json", "--replace", "lot=lot"]);
    assert!(
        !std::fs::read_to_string(dir.join("talk.json"))
            .unwrap()
            .contains("speaker")
    );
    ok(&dir, &["subtitles", "project.json", "--export", "talk.srt"]);
    assert_eq!(
        std::fs::read_to_string(dir.join("talk.srt")).unwrap(),
        "1\n00:00:00,500 --> 00:00:01,800\nWe sold 1,500.\n\n2\n00:00:03,000 --> 00:00:03,900\nThat is a lot.\n\n"
    );

    let answer = ok(
        &dir,
        &["subtitles", "project.json", "--export", "cues.json"],
    );
    assert_eq!(
        (answer["format"].clone(), answer["language"].clone()),
        (json!("json"), json!("en"))
    );
    let cues: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("cues.json")).unwrap()).unwrap();
    assert_eq!(
        cues,
        json!({"language": "en", "cues": [
            {"id": 1, "start": 0.5, "end": 1.8, "text": "We sold 1,500."},
            {"id": 2, "start": 3.0, "end": 3.9, "text": "That is a lot."}]})
    );
    // An agent translates the text, and only the text.
    let mut translated = cues.clone();
    translated["language"] = json!("es");
    translated["cues"][0]["text"] = json!("Vendimos 1.500.");
    translated["cues"][1]["text"] = json!("Es mucho.");
    std::fs::write(dir.join("cues.es.json"), translated.to_string()).unwrap();
    let answer = ok(
        &dir,
        &[
            "subtitles",
            "project.json",
            "cues.es.json",
            "--check",
            "--against",
            "cues.json",
        ],
    );
    assert_eq!(
        (answer["errors"].clone(), answer["warnings"].clone()),
        (json!(0), json!(0))
    );

    // A careless one: a cue left out, one invented, a number lost, and
    // one too long to read in its time. Nothing is added.
    let mut careless = translated.clone();
    careless["cues"] = json!([
        {"id": 1, "start": 0.5, "end": 1.8, "text": "Vendimos muchísimas unidades este año, de verdad."},
        {"id": 7, "start": 5.0, "end": 5.5, "text": "¡Hola!"}]);
    std::fs::write(dir.join("careless.json"), careless.to_string()).unwrap();
    let before = std::fs::read(dir.join("project.json")).unwrap();
    let (code, answer) = run(
        &dir,
        &[
            "subtitles",
            "project.json",
            "careless.json",
            "--against",
            "cues.json",
            "--track",
            "subs_es",
        ],
    );
    assert_eq!(code, 2);
    let found: Vec<(String, String)> = answer["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["code"].as_str().unwrap().into(),
                i["path"].as_str().unwrap().into(),
            )
        })
        .collect();
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("cue_missing", "/cues/2"),
            ("cue_unknown", "/cues/7"),
            ("cue_digits", "/cues/1"),
            ("cue_too_fast", "/cues/1"),
        ]
    );
    assert_eq!(std::fs::read(dir.join("project.json")).unwrap(), before);

    // The good one goes onto a track of its own, its times those of the
    // English captions, and the track says its language.
    ok(&dir, &["subtitles", "project.json"]);
    ok(
        &dir,
        &[
            "subtitles",
            "project.json",
            "cues.es.json",
            "--against",
            "cues.json",
            "--track",
            "subs_es",
        ],
    );
    let project: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    let track = |id: &str| -> Value {
        project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == json!(id))
            .unwrap()
            .clone()
    };
    assert_eq!(track("subs_es")["language"], json!("es"));
    let times = |id: &str| -> Vec<(Value, Value)> {
        track(id)["clips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["start"].clone(), c["duration"].clone()))
            .collect()
    };
    assert_eq!(times("subs_es"), times("subs"));
    let answer = ok(
        &dir,
        &[
            "subtitles",
            "project.json",
            "--export",
            "es.json",
            "--from",
            "subs_es",
        ],
    );
    assert_eq!(answer["language"], json!("es"));
    let back: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("es.json")).unwrap()).unwrap();
    assert_eq!(back, translated);
    // A subtitle file per language, straight from the cue file.
    ok(
        &dir,
        &[
            "subtitles",
            "project.json",
            "cues.es.json",
            "--export",
            "talk.es.vtt",
        ],
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("talk.es.vtt")).unwrap(),
        "WEBVTT\n\n00:00:00.500 --> 00:00:01.800\nVendimos 1.500.\n\n00:00:03.000 --> 00:00:03.900\nEs mucho.\n\n"
    );
}
