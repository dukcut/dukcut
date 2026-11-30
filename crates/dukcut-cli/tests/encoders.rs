//! `render --encoder` and `dukcut encoders`: what each refusal exits with,
//! and the answer that says which encoder wrote the video.

mod common;

use common::{run, workspace};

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
