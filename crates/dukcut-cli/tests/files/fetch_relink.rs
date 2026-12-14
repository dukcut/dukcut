//! `dukcut fetch` against a server the test runs on 127.0.0.1, and
//! `dukcut relink` on files moved and renamed under a project. Kept in the
//! `init` test binary, since each test binary links dukcut again.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::common::{ok, run, workspace, write_wav};

/// A WAV file of `seconds` at 8 kHz whose samples follow `seed`.
fn wav_bytes(dir: &Path, name: &str, seconds: usize, seed: i16) -> Vec<u8> {
    let samples: Vec<i16> = (0..8000 * seconds)
        .map(|n| ((n as i32 * seed as i32) % 2000) as i16)
        .collect();
    let path = dir.join(name);
    write_wav(&path, 8000, 1, &samples);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    bytes
}

/// What the server answers: by path, a status, headers and a body.
type Routes = Arc<Mutex<Vec<(String, u16, Vec<(String, String)>, Vec<u8>)>>>;

/// Serves `routes` on 127.0.0.1 until the test ends, answering a request
/// whose If-None-Match is the route's ETag with 304; returns its address.
fn serve(routes: Routes) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap_or(0);
            let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut asked = None;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("if-none-match")
                {
                    asked = Some(value.trim().to_string());
                }
            }
            let path = path.split('?').next().unwrap_or("").to_string();
            let routes = routes.lock().unwrap();
            let found = routes.iter().find(|route| route.0 == path);
            let (status, headers, body) = match found {
                Some((_, status, headers, body)) => {
                    let etag = headers.iter().find(|(name, _)| name == "ETag");
                    match (etag, &asked) {
                        (Some((_, etag)), Some(asked)) if etag == asked => {
                            (304, headers.clone(), Vec::new())
                        }
                        _ => (*status, headers.clone(), body.clone()),
                    }
                }
                None => (404, Vec::new(), b"no".to_vec()),
            };
            let mut stream = stream;
            let mut head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
            if !headers.iter().any(|(name, _)| name == "Content-Length") && status != 304 {
                head.push_str(&format!("Content-Length: {}\r\n", body.len()));
            }
            for (name, value) in &headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    address
}

fn route(
    path: &str,
    status: u16,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (String, u16, Vec<(String, String)>, Vec<u8>) {
    let headers = headers
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    (path.to_string(), status, headers, body.to_vec())
}

fn project(assets: Value) -> String {
    let clips: Vec<Value> = assets
        .as_object()
        .unwrap()
        .keys()
        .enumerate()
        .map(|(n, id)| json!({"id": format!("c{n}"), "asset": id, "start": n, "duration": 1}))
        .collect();
    json!({"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
        "assets": assets,
        "tracks": [{"id": "a", "kind": "audio", "clips": clips}]})
    .to_string()
}

fn codes(answer: &Value) -> Vec<String> {
    answer["issues"]
        .as_array()
        .map(|issues| {
            issues
                .iter()
                .map(|issue| issue["code"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn asset(dir: &Path, id: &str) -> Value {
    let text = std::fs::read_to_string(dir.join("project.json")).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["assets"][id].clone()
}

#[test]
fn fetch_downloads_checks_and_refuses() {
    let dir = workspace("fetch");
    let music = wav_bytes(&dir, "m.wav", 1, 7);
    let other = wav_bytes(&dir, "o.wav", 1, 11);
    let routes: Routes = Arc::new(Mutex::new(vec![
        route("/stock/Take%201.wav", 200, &[("ETag", "\"v1\"")], &music),
        route("/music", 200, &[("Content-Type", "audio/wav")], &other),
        route("/..%2F..%2Fescape.wav", 200, &[], &music),
        route("/loop", 302, &[("Location", "/loop")], b""),
        route("/to-file", 302, &[("Location", "file:///etc/passwd")], b""),
        route(
            "/page.wav",
            200,
            &[("Content-Type", "text/html")],
            b"<html>not media</html>",
        ),
        route("/big.wav", 200, &[], &vec![0; 1_200_000]),
    ]));
    let server = serve(routes.clone());
    let sha = |bytes: &[u8]| dukcut_core::sha256::hex(bytes);
    std::fs::create_dir(dir.join("media")).unwrap();
    let assets = json!({
        "take": {"url": format!("{server}/stock/Take%201.wav"), "sha256": sha(&music)},
        "music": {"url": format!("http://me:hunter2@{}/music?token=s3cr3t", &server[7..])},
        "escape": {"url": format!("{server}/..%2F..%2Fescape.wav")},
    });
    std::fs::write(dir.join("project.json"), project(assets)).unwrap();

    // Not fetched: one issue per asset, naming the command.
    let (code, answer) = run(&dir, &["validate", "project.json"]);
    assert_eq!(code, 2);
    assert_eq!(codes(&answer), ["asset_not_fetched"; 3]);
    let hint = answer["issues"][0]["hint"].as_str().unwrap();
    assert!(hint.contains("dukcut fetch project.json"), "{hint}");
    assert!(!answer.to_string().contains("hunter2"), "{answer}");

    // A server on this machine is refused unless allowed.
    let (code, answer) = run(&dir, &["fetch", "project.json"]);
    assert_eq!(code, 2, "{answer}");
    assert_eq!(codes(&answer), ["fetch_refused_private"]);
    let dry = ok(
        &dir,
        &["fetch", "project.json", "--allow-private", "--dry-run"],
    );
    assert_eq!(dry["saved"], false);
    assert!(asset(&dir, "take")["path"].is_null());

    let fetched = ok(&dir, &["fetch", "project.json", "--allow-private"]);
    let text = fetched.to_string();
    assert!(
        !text.contains("hunter2") && !text.contains("s3cr3t"),
        "{text}"
    );
    assert_eq!(fetched["folder"], "media");
    let take = asset(&dir, "take");
    let path = take["path"].as_str().unwrap();
    assert!(
        path.starts_with("media/Take_1-") && path.ends_with(".wav"),
        "{path}"
    );
    assert_eq!(std::fs::read(dir.join(path)).unwrap(), music);
    assert_eq!(take["fingerprint"]["size"], music.len());
    // The extension comes from Content-Type when the address has none.
    assert!(
        asset(&dir, "music")["path"]
            .as_str()
            .unwrap()
            .ends_with(".wav")
    );
    // A name made of separators and dots stays in the folder.
    let escape = asset(&dir, "escape")["path"].as_str().unwrap().to_string();
    assert!(
        escape.starts_with("media/") && !escape[6..].contains('/'),
        "{escape}"
    );
    for answer in fetched["assets"].as_array().unwrap() {
        assert_eq!(answer["status"], "downloaded", "{answer}");
    }
    assert_eq!(fetched["assets"][2]["sha256"], sha(&music));
    // Offline from now on: the server has nothing, and it validates and renders.
    routes.lock().unwrap().clear();
    ok(&dir, &["validate", "project.json"]);
    ok(&dir, &["render", "project.json", "-o", "out.wav"]);
    let again = ok(&dir, &["fetch", "project.json", "--allow-private"]);
    assert_eq!(again["assets"][0]["status"], "present");
    assert_eq!(again["saved"], false);

    // Asked again: unchanged while the ETag is the same, downloaded again
    // when it changed.
    routes.lock().unwrap().push(route(
        "/stock/Take%201.wav",
        200,
        &[("ETag", "\"v1\"")],
        &music,
    ));
    let asked = ok(
        &dir,
        &[
            "fetch",
            "project.json",
            "--allow-private",
            "--update",
            "--asset",
            "take",
        ],
    );
    assert_eq!(asked["assets"][0]["status"], "unchanged", "{asked}");
    assert_eq!(asked["saved"], false);
    *routes.lock().unwrap() = vec![route(
        "/stock/Take%201.wav",
        200,
        &[("ETag", "\"v2\"")],
        &other,
    )];
    let (code, answer) = run(
        &dir,
        &[
            "fetch",
            "project.json",
            "--allow-private",
            "--update",
            "--asset",
            "take",
        ],
    );
    // Pinned to the old content: refused, and the file kept is the old one.
    assert_eq!(code, 2);
    assert_eq!(codes(&answer), ["sha256_mismatch"]);
    assert_eq!(std::fs::read(dir.join(path)).unwrap(), music);
    ok(
        &dir,
        &[
            "edit",
            "project.json",
            r#"[{"op": "set_asset", "id": "take", "fields": {"sha256": null}}]"#,
        ],
    );
    let updated = ok(
        &dir,
        &[
            "fetch",
            "project.json",
            "--allow-private",
            "--update",
            "--asset",
            "take",
        ],
    );
    assert_eq!(updated["assets"][0]["status"], "updated");
    assert_eq!(std::fs::read(dir.join(path)).unwrap(), other);
    assert_eq!(asset(&dir, "take")["fingerprint"]["ends"], sha(&other));
    // Undone like any edit.
    ok(&dir, &["undo", "project.json"]);
    assert_eq!(asset(&dir, "take")["fingerprint"]["ends"], sha(&music));

    // Every refusal, with the file left nowhere.
    let refused = |url: String, extra: &[&str]| {
        let assets = json!({"x": {"url": url}});
        std::fs::write(dir.join("one.json"), project(assets)).unwrap();
        let mut arguments = vec!["fetch", "one.json", "--allow-private"];
        arguments.extend(extra);
        let (code, answer) = run(&dir, &arguments);
        assert_ne!(code, 0, "{answer}");
        answer
    };
    *routes.lock().unwrap() = vec![
        route("/loop", 302, &[("Location", "/loop")], b""),
        route("/to-file", 302, &[("Location", "file:///etc/passwd")], b""),
        route(
            "/page.wav",
            200,
            &[("Content-Type", "text/html")],
            b"<html>not media</html>",
        ),
        route("/big.wav", 200, &[], &vec![0; 1_200_000]),
    ];
    assert_eq!(
        codes(&refused(format!("{server}/loop"), &[])),
        ["fetch_refused_redirect"]
    );
    assert_eq!(
        codes(&refused(format!("{server}/to-file"), &[])),
        ["fetch_refused_redirect"]
    );
    assert_eq!(
        codes(&refused(format!("{server}/page.wav"), &[])),
        ["fetch_not_media"]
    );
    assert_eq!(
        codes(&refused(format!("{server}/big.wav"), &["--max-size", "1"])),
        ["fetch_too_large"]
    );
    let gone = refused(
        format!("http://me:hunter2@{}/gone?sig=abc", &server[7..]),
        &[],
    );
    assert_eq!(codes(&gone), ["fetch_status"]);
    assert!(
        !gone.to_string().contains("hunter2") && !gone.to_string().contains("abc"),
        "{gone}"
    );
    let (code, answer) = run(&dir, &["validate", "one.json"]);
    assert_eq!(code, 2);
    assert_eq!(codes(&answer), ["asset_not_fetched"]);
    std::fs::write(
        dir.join("one.json"),
        project(json!({"x": {"url": "file:///etc/passwd"}})),
    )
    .unwrap();
    let (_, answer) = run(&dir, &["validate", "one.json"]);
    assert_eq!(codes(&answer), ["invalid_url"]);
    let left: Vec<String> = std::fs::read_dir(dir.join("media"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left.len(), 3, "{left:?}");
    // Added by url in an edit, it waits for fetch until a clip plays it.
    let add = r#"{"op": "add_asset", "id": "later", "url": "https://example.com/later.mp4"}"#;
    let added = ok(&dir, &["edit", "project.json", add]);
    assert_eq!(
        added["changes"],
        json!(["+ asset later https://example.com/later.mp4"])
    );
}

#[test]
fn relink_finds_moved_and_renamed_files() {
    use dukcut_media::testing::{Tags, Video, write_video};
    let dir = workspace("relink");
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let video = Video {
        encoder: "ffv1",
        format: "yuv420p",
        width: 64,
        height: 36,
        frames: 30,
        gop: 1,
        tags: Tags::default(),
    };
    let written = write_video(&dir.join("media/shot.mkv"), &video, |n, frame| {
        frame.data_mut(0).fill(40 + n as u8 * 4);
        frame.data_mut(1).fill(128);
        frame.data_mut(2).fill(128);
    })
    .unwrap();
    if !written {
        return;
    }
    std::fs::write(dir.join("media/voice.wav"), wav_bytes(&dir, "v.wav", 1, 5)).unwrap();
    std::fs::write(dir.join("media/song.wav"), wav_bytes(&dir, "s.wav", 1, 9)).unwrap();
    let json = json!({"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
        "assets": {"shot": {"path": "media/shot.mkv"}, "voice": {"path": "media/voice.wav"},
                   "song": {"path": "media/song.wav"}},
        "tracks": [{"id": "v", "kind": "video", "clips": [{"id": "s", "asset": "shot", "start": 0, "duration": 1}]},
                   {"id": "a", "kind": "audio", "clips": [{"id": "v1", "asset": "voice", "start": 0, "duration": 1},
                        {"id": "s1", "asset": "song", "start": 1, "duration": 1}]}]});
    std::fs::write(dir.join("project.json"), json.to_string()).unwrap();
    let first = ok(&dir, &["render", "project.json", "-o", "out.mp4"]);
    assert!(first["encoded_frames"].as_i64().unwrap() > 0);

    // Remembered, the shot is known by its content: the pieces are drawn
    // once more, then never again for a move.
    let remembered = ok(&dir, &["relink", "project.json", "--remember"]);
    assert_eq!(
        remembered["files"].as_array().unwrap().len(),
        3,
        "{remembered}"
    );
    ok(&dir, &["render", "project.json", "-o", "out.mp4"]);

    // Moved into a folder, renamed, and replaced by another file of the
    // same name.
    std::fs::create_dir_all(dir.join("footage/day1")).unwrap();
    std::fs::rename(
        dir.join("media/shot.mkv"),
        dir.join("footage/day1/shot.mkv"),
    )
    .unwrap();
    std::fs::rename(
        dir.join("media/voice.wav"),
        dir.join("footage/narration.wav"),
    )
    .unwrap();
    // The song leaves the project's folder; another of its name comes in.
    let elsewhere = workspace("relink-elsewhere").join("song-old.wav");
    std::fs::rename(dir.join("media/song.wav"), &elsewhere).unwrap();
    std::fs::write(dir.join("footage/song.wav"), wav_bytes(&dir, "x.wav", 1, 3)).unwrap();
    let (code, answer) = run(&dir, &["validate", "project.json"]);
    assert_eq!(code, 2);
    assert_eq!(codes(&answer), ["asset_unreadable"; 3]);
    assert!(
        answer["issues"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("dukcut relink project.json")
    );

    let before = std::fs::read_to_string(dir.join("project.json")).unwrap();
    let plan = ok(&dir, &["relink", "project.json", "--dry-run"]);
    assert_eq!(
        std::fs::read_to_string(dir.join("project.json")).unwrap(),
        before
    );
    let status = |answer: &Value, id: &str| {
        let file = answer["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["id"] == id)
            .unwrap()
            .clone();
        (file["status"].as_str().unwrap().to_string(), file)
    };
    assert_eq!(status(&plan, "shot").0, "would_link");
    let (song, file) = status(&plan, "song");
    assert_eq!(song, "name_only", "{file}");
    assert_eq!(file["candidates"], json!(["footage/song.wav"]));

    let linked = ok(&dir, &["relink", "project.json"]);
    let (shot, file) = status(&linked, "shot");
    assert_eq!(
        (shot.as_str(), &file["by"], &file["path"]),
        (
            "linked",
            &json!("fingerprint"),
            &json!("footage/day1/shot.mkv")
        )
    );
    let (_, file) = status(&linked, "voice");
    assert_eq!(
        (&file["by"], &file["path"]),
        (&json!("fingerprint"), &json!("footage/narration.wav"))
    );
    assert_eq!(status(&linked, "song").0, "name_only");
    // The right song, given by hand, and everything holds again.
    let given = format!("song={}", elsewhere.display());
    let relinked = ok(&dir, &["relink", "project.json", "--asset", &given]);
    let absolute = elsewhere.canonicalize().unwrap().display().to_string();
    assert_eq!(asset(&dir, "song")["path"], absolute.as_str());
    // Not portable, and said so.
    assert_eq!(relinked["outside"], json!([]));
    assert_eq!(
        ok(&dir, &["relink", "project.json", "--dry-run"])["outside"],
        json!([absolute])
    );
    ok(&dir, &["validate", "project.json"]);
    let moved = ok(&dir, &["render", "project.json", "-o", "out.mp4"]);
    assert_eq!(moved["encoded_frames"], 0, "{moved}");
}

#[test]
fn repair_distinguishes_unreadable_projects_from_history_failures() {
    let dir = crate::common::TestDir::new("repair-open");
    for command in ["fetch", "relink"] {
        let (code, answer) = run(&dir, &[command, "missing.json"]);
        assert_eq!(code, 2);
        assert_eq!(codes(&answer), ["unreadable_project"]);
    }
    std::fs::write(dir.join("project.json"), project(json!({}))).unwrap();
    std::fs::write(dir.join(".dukcut"), "blocked").unwrap();
    let (code, answer) = run(&dir, &["relink", "project.json"]);
    assert_eq!(code, 1);
    assert!(answer["error"].is_string());
}

#[test]
fn fetch_rechecks_the_source_after_a_concurrent_edit() {
    for changed in [false, true] {
        let dir = crate::common::TestDir::new("fetch-concurrent");
        let bytes = wav_bytes(&dir, "source.wav", 1, 7);
        std::fs::write(dir.join("old.wav"), &bytes).unwrap();
        std::fs::create_dir(dir.join("media")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/take.wav", listener.local_addr().unwrap());
        std::fs::write(
            dir.join("project.json"),
            project(json!({"music":{"path":"old.wav","url":url}})),
        )
        .unwrap();
        let cwd = dir.to_path_buf();
        // The server withholds the response until a cooperating writer finishes.
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let op = if changed {
                r#"{"op":"set_asset","id":"music","fields":{"url":"https://example.org/changed.wav"}}"#
            } else {
                r#"{"op":"add_marker","id":"keep","at":0.2}"#
            };
            ok(&cwd, &["edit", "project.json", op]);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            stream.write_all(&bytes).unwrap();
        });
        let (code, answer) = run(
            &dir,
            &[
                "fetch",
                "project.json",
                "--allow-private",
                "--update",
                "--timeout",
                "10",
            ],
        );
        assert_eq!(code, if changed { 2 } else { 0 }, "{answer}");
        server.join().unwrap();
        if changed {
            assert_eq!(codes(&answer), ["revision_conflict"]);
            assert_eq!(asset(&dir, "music")["path"], "old.wav");
            assert_eq!(std::fs::read_dir(dir.join("media")).unwrap().count(), 0);
        } else {
            assert_eq!(answer["saved"], true);
            assert_eq!(
                ok(&dir, &["markers", "project.json"])["markers"][0]["id"],
                "keep"
            );
        }
    }
}

#[test]
fn a_late_placement_failure_keeps_the_first_download_recorded() {
    let dir = crate::common::TestDir::new("fetch-placement");
    let bytes = wav_bytes(&dir, "m.wav", 1, 7);
    let server = serve(Arc::new(Mutex::new(vec![
        route("/a.wav", 200, &[], &bytes),
        route("/b.wav", 200, &[], &bytes),
    ])));
    let second = format!("{server}/b.wav");
    let media = dir.join("media");
    std::fs::create_dir_all(media.join(dukcut_core::remote::file_name(&second, None))).unwrap();
    let assets = json!({"a":{"url":format!("{server}/a.wav")},"b":{"url":second}});
    std::fs::write(dir.join("project.json"), project(assets)).unwrap();
    let (code, answer) = run(&dir, &["fetch", "project.json", "--allow-private"]);
    assert_eq!(code, 1, "{answer}");
    let first = asset(&dir, "a");
    assert_eq!(
        std::fs::read(dir.join(first["path"].as_str().unwrap())).unwrap(),
        bytes
    );
    assert!(first["fingerprint"].is_object());
    assert!(asset(&dir, "b")["path"].is_null());
    ok(&dir, &["undo", "project.json"]);
    assert!(asset(&dir, "a")["path"].is_null());
}
