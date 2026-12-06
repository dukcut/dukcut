//! The linter's rules, each on sources with exactly known content: what
//! it reports, where and with which numbers, and the look-alikes it must
//! leave alone.

use crate::common;

use std::f64::consts::PI;
use std::path::Path;

use common::{
    RATE, has_font,
    media::{make_clip, make_source, sine, tone, wav},
    options, workspace,
};
use dukcut_core::Timeline;
use dukcut_core::edit::{Op, apply};
use dukcut_core::project::CheckRule;
use dukcut_engine::RenderOptions;
use dukcut_engine::check::{CheckOptions, Finding, Level, inspect};
use dukcut_engine::image::Image;

/// Deterministic noise of the given amplitude, like the hiss of speech.
fn noise(amplitude: f64) -> impl Fn(f64) -> f64 {
    move |t| {
        let n = (t * RATE as f64).round() as u64;
        let x = n
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407)
            >> 33;
        amplitude * ((x % 2001) as f64 / 1000.0 - 1.0)
    }
}

fn png(dir: &Path, name: &str, width: u32, height: u32, color: [u8; 3]) {
    Image::new(width, height, color)
        .save_png(&dir.join(name))
        .unwrap();
}

/// A transcript of `words` (text, start, end) next to `media`.
fn transcript(dir: &Path, media: &str, words: &[(&str, f64, f64)]) {
    let words: Vec<String> = words
        .iter()
        .map(|(text, start, end)| {
            format!(r#"{{"text": "{text}", "start": {start}, "end": {end}}}"#)
        })
        .collect();
    let (start, end) = (0.0, 100.0);
    std::fs::write(
        dir.join(format!("{media}.transcript.json")),
        format!(
            r#"{{"version": 1, "segments": [{{"start": {start}, "end": {end}, "text": "", "words": [{}]}}]}}"#,
            words.join(", ")
        ),
    )
    .unwrap();
}

/// Writes and loads a project; `top` goes at its top level (a leading comma).
fn project(dir: &Path, output: &str, assets: &str, tracks: &str, top: &str) -> Timeline {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{output}}},
            "assets": {{{assets}}}, "tracks": [{tracks}]{top}}}"#
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    match dukcut_engine::load(&path) {
        Ok(timeline) => timeline,
        Err(issues) => panic!("{issues:?}"),
    }
}

fn only(codes: &[&str]) -> CheckOptions {
    CheckOptions {
        only: Some(
            codes
                .iter()
                .map(|code| CheckRule::parse(code).unwrap())
                .collect(),
        ),
        ..Default::default()
    }
}

fn quick(codes: &[&str]) -> CheckOptions {
    CheckOptions {
        pictures: false,
        audio: false,
        ..only(codes)
    }
}

fn found(timeline: &Timeline, options: &CheckOptions) -> Vec<Finding> {
    inspect(timeline, options).unwrap().findings
}

/// Code, clip and time span of each finding.
fn summary(findings: &[Finding]) -> Vec<(&'static str, String, f64, f64)> {
    findings
        .iter()
        .map(|f| {
            (
                f.code,
                f.clip.clone().unwrap_or_default(),
                (f.start * 1000.0).round() / 1000.0,
                (f.end * 1000.0).round() / 1000.0,
            )
        })
        .collect()
}

#[test]
fn upscaled_reports_media_drawn_larger_than_its_source() {
    let dir = workspace("check-upscaled");
    png(&dir, "small.png", 160, 90, [90, 120, 150]);
    png(&dir, "big.png", 640, 360, [90, 120, 150]);
    png(&dir, "edge.png", 214, 120, [90, 120, 150]);
    png(&dir, "full.png", 320, 180, [90, 120, 150]);
    let timeline = project(
        &dir,
        "",
        r#""small": {"path": "small.png"}, "big": {"path": "big.png"},
           "edge": {"path": "edge.png"}, "full": {"path": "full.png"}"#,
        r#"{"id": "v1", "kind": "video", "clips": [
            {"id": "soft", "asset": "small", "start": 0, "duration": 1},
            {"id": "sharp", "asset": "big", "start": 1, "duration": 1, "scale": 1.5},
            {"id": "close", "asset": "edge", "start": 2, "duration": 1},
            {"id": "blurred", "asset": "small", "start": 3, "duration": 1, "effects": {"blur": 0.02}},
            {"id": "zoomed", "composition": "group", "start": 4, "duration": 1, "scale": 3},
            {"id": "streaked", "asset": "small", "start": 5, "duration": 1,
             "effects": {"directional_blur": {}, "zoom_blur": {"amount": 0}}},
            {"id": "split", "asset": "small", "start": 6, "duration": 1, "effects": {"rgb_split": {}}}]}"#,
        r#", "compositions": {"group": {"tracks": [{"id": "g1", "kind": "video", "clips": [
               {"id": "inner", "asset": "full", "start": 0, "duration": 1}]}]}}"#,
    );
    let findings = found(&timeline, &quick(&["upscaled"]));
    assert_eq!(
        summary(&findings),
        [
            ("upscaled", "soft".into(), 0.0, 1.0),
            // Inside a composition enlarged three times.
            ("upscaled", "zoomed/inner".into(), 4.0, 5.0),
            // Streaks hide softness as a blur does; colour fringes do not.
            ("upscaled", "split".into(), 6.0, 7.0),
        ]
    );
    assert!(
        findings[0]
            .message
            .contains("2.00× larger than its source (160x90)"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0].hint.contains("lower scale to 0.75 or less"),
        "{}",
        findings[0].hint
    );
    assert!(
        findings[1].message.contains("3.00×"),
        "{}",
        findings[1].message
    );
    assert_eq!(findings[0].track.as_deref(), Some("v1"));
}

#[test]
fn upscaled_reports_text_and_shapes_only_in_compositions_scaled_past_their_budget() {
    // Text and shapes are drawn for the scale they are shown at, so a
    // large scale of their own leaves them sharp, and so is a composition,
    // but on a canvas at most twice the output's each way: what it holds
    // is enlarged past that, and a composition inside one only has what
    // the outer one leaves.
    let dir = workspace("check-upscaled-drawn");
    let timeline = project(
        &dir,
        "",
        "",
        r##"{"id": "v1", "kind": "video", "clips": [
            {"id": "title", "text": {"content": "Hi", "size": 0.1}, "start": 0, "duration": 1, "scale": [{"t": 0, "v": 1}, {"t": 1, "v": 3}]},
            {"id": "pop", "text": {"content": "Hi", "size": 0.1}, "start": 1, "duration": 1, "scale": 1.2},
            {"id": "star", "shape": {"kind": "star", "size": [0.1, 0.1], "color": "#ffffff"}, "start": 2, "duration": 1, "scale": 5},
            {"id": "blurred", "text": {"content": "Hi", "size": 0.1}, "start": 3, "duration": 1, "scale": 3, "effects": {"blur": 0.02}},
            {"id": "zoomed", "composition": "group", "start": 4, "duration": 1, "scale": 3},
            {"id": "grown", "composition": "large", "start": 5, "duration": 1, "scale": 2},
            {"id": "far", "composition": "group", "start": 6, "duration": 1, "scale": 4},
            {"id": "pair", "composition": "outer", "start": 7, "duration": 1, "scale": 1.5},
            {"id": "deep", "composition": "outer", "start": 8, "duration": 1, "scale": 2},
            {"id": "shrunk_in_far", "composition": "small", "start": 9, "duration": 1, "scale": 4}]}"##,
        r##", "compositions": {"group": {"tracks": [{"id": "g1", "kind": "video", "clips": [
               {"id": "inner", "text": {"content": "Hi", "size": 0.1}, "start": 0, "duration": 1}]}]},
             "large": {"tracks": [{"id": "g2", "kind": "video", "clips": [
               {"id": "star3", "shape": {"kind": "star", "size": [0.1, 0.1]}, "start": 0, "duration": 1, "scale": 3}]}]},
             "outer": {"tracks": [{"id": "g3", "kind": "video", "clips": [
               {"id": "twice", "composition": "group", "start": 0, "duration": 1, "scale": 2}]}]},
             "small": {"tracks": [{"id": "g4", "kind": "video", "clips": [
               {"id": "half", "composition": "group", "start": 0, "duration": 1, "scale": 0.5}]}]}}"##,
    );
    let findings = found(&timeline, &quick(&["upscaled"]));
    assert_eq!(
        summary(&findings),
        [
            // Drawn on a canvas twice as large, and enlarged twice more.
            ("upscaled", "far/inner".into(), 6.0, 7.0),
            // Shown 4 times larger too: the outer composition drawn twice
            // as large leaves the inner one nothing.
            ("upscaled", "deep/twice/inner".into(), 8.0, 9.0),
            // Shrinking an inner composition does not undo the outer
            // canvas's 2× enlargement.
            ("upscaled", "shrunk_in_far/half/inner".into(), 9.0, 10.0),
        ]
    );
    for finding in &findings {
        assert!(
            finding
                .message
                .contains("text inner is enlarged 2.00× with the composition it is in"),
            "{}",
            finding.message
        );
        assert!(
            finding.hint.contains("scale the composition less"),
            "{}",
            finding.hint
        );
    }
}

#[test]
fn short_clip_reports_flashes_and_slivers_but_not_shapes() {
    let dir = workspace("check-short");
    png(&dir, "a.png", 320, 180, [90, 120, 150]);
    let tracks = r##"{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "asset": "a", "start": 0, "duration": 1},
            {"id": "b", "asset": "a", "start": 1, "duration": 0.1},
            {"id": "c", "asset": "a", "start": 1.1, "duration": 0.9},
            {"id": "d", "asset": "a", "start": 2, "duration": 0.16666667}]},
        {"id": "v2", "kind": "video", "clips": [
            {"id": "e", "asset": "a", "start": 0, "duration": 0.5, "scale": 0.5},
            {"id": "f", "asset": "a", "start": 0.56666667, "duration": 0.5, "scale": 0.5},
            {"id": "flash", "shape": {"size": [1, 1], "color": "#ffffff"}, "start": 1.5, "duration": 0.06666667}]}"##;
    let timeline = project(&dir, "", r#""a": {"path": "a.png"}"#, tracks, "");
    let findings = found(&timeline, &quick(&["short_clip"]));
    assert_eq!(
        summary(&findings),
        [
            ("short_clip", "f".into(), 0.5, 0.567),
            ("short_clip", "b".into(), 1.0, 1.1),
        ]
    );
    assert!(
        findings[1].message.contains("3 frames (0.100s)"),
        "{}",
        findings[1].message
    );
    assert!(
        findings[1]
            .hint
            .contains(r#"{"op":"remove_clip","clip":"b","ripple":true}"#),
        "{}",
        findings[1].hint
    );
    assert!(
        findings[0]
            .message
            .contains("2-frame gap between clips e and f"),
        "{}",
        findings[0].message
    );

    // Silenced for one clip, by the project; the rest still reported.
    let timeline = project(
        &dir,
        "",
        r#""a": {"path": "a.png"}"#,
        tracks,
        r#", "check": {"ignore": ["short_clip:b"]}"#,
    );
    let report = inspect(&timeline, &quick(&["short_clip"])).unwrap();
    assert_eq!(
        summary(&report.findings),
        [("short_clip", "f".into(), 0.5, 0.567)]
    );
    assert_eq!(report.ignored, 1);
    // A track id silences what is on it.
    let timeline = project(
        &dir,
        "",
        r#""a": {"path": "a.png"}"#,
        tracks,
        r#", "check": {"ignore": ["short_clip:v2", "short_clip:v1"]}"#,
    );
    assert_eq!(inspect(&timeline, &quick(&[])).unwrap().ignored, 0);
    assert_eq!(
        inspect(&timeline, &quick(&["short_clip"])).unwrap().ignored,
        2
    );
    // --only and --skip.
    assert!(found(&timeline, &quick(&["upscaled"])).is_empty());
    let skipping = CheckOptions {
        pictures: false,
        audio: false,
        skip: vec![CheckRule::ShortClip],
        ..Default::default()
    };
    assert!(
        found(&timeline, &skipping)
            .iter()
            .all(|finding| finding.code != "short_clip")
    );

    // An entry that names no rule is a mistake in the project.
    std::fs::write(
        dir.join("project.json"),
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.png"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [{"id": "a", "asset": "a", "start": 0, "duration": 1}]}],
            "check": {"ignore": ["short_clips"]}}"#,
    )
    .unwrap();
    let issues = dukcut_engine::load(&dir.join("project.json")).unwrap_err();
    assert_eq!(
        (issues[0].code, issues[0].path.as_str()),
        ("invalid_value", "/check/ignore/0")
    );
}

#[test]
fn text_too_small_and_too_brief_judge_size_and_reading_time() {
    if !has_font() {
        return;
    }
    let dir = workspace("check-text-size");
    let timeline = project(
        &dir,
        "",
        "",
        r#"{"id": "t", "kind": "video", "clips": [
            {"id": "tiny", "text": {"content": "Hi", "size": 0.02}, "start": 0, "duration": 3},
            {"id": "fine", "text": {"content": "Hi", "size": 0.03}, "start": 3, "duration": 3},
            {"id": "pops", "text": {"content": "Hi", "size": 0.05}, "start": 6, "duration": 3,
             "scale": [{"t": 0, "v": 0.1}, {"t": 0.2, "v": 1}]},
            {"id": "rushed", "text": {"content": "Hello world, how are you"}, "start": 9, "duration": 0.5},
            {"id": "read", "text": {"content": "Hello world, how are you"}, "start": 10, "duration": 1.2},
            {"id": "said", "start": 12, "duration": 0.5,
             "text": {"words": [{"text": "Hello", "start": 0, "end": 0.2}, {"text": "world, how are you", "start": 0.2, "end": 0.5}],
                      "karaoke": {}}}]}"#,
        "",
    );
    let findings = found(&timeline, &quick(&["text_too_small", "text_too_brief"]));
    assert_eq!(
        summary(&findings),
        [
            ("text_too_small", "tiny".into(), 0.0, 3.0),
            ("text_too_brief", "rushed".into(), 9.0, 9.5),
        ]
    );
    assert!(
        findings[0].message.contains("2.0% of the picture's height"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[1]
            .message
            .contains("shows 20 characters for 0.50s; reading them takes about 1.10s"),
        "{}",
        findings[1].message
    );
    assert!(
        findings[1]
            .hint
            .contains(r#"{"op":"trim","clip":"rushed","tail":-0.6}"#),
        "{}",
        findings[1].hint
    );
}

#[test]
fn unsafe_area_keeps_text_off_the_controls_of_a_vertical_video() {
    if !has_font() {
        return;
    }
    let dir = workspace("check-unsafe");
    let vertical = |y: f64| {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 180, "height": 320, "fps": 30}},
                "tracks": [{{"id": "t", "kind": "video", "clips": [
                    {{"id": "cap", "text": {{"content": "Caption", "size": 0.05}}, "start": 0, "duration": 2,
                     "position": [0, {y}]}}]}}]}}"#
        );
        std::fs::write(dir.join("project.json"), json).unwrap();
        let timeline = dukcut_engine::load(&dir.join("project.json")).unwrap();
        found(
            &timeline,
            &quick(&["unsafe_area", "text_near_edge", "text_clipped"]),
        )
    };
    let low = vertical(0.8);
    assert_eq!(summary(&low), [("unsafe_area", "cap".into(), 0.0, 2.0)]);
    assert!(
        low[0]
            .message
            .contains("from the bottom edge (keep 15%: app controls cover it"),
        "{}",
        low[0].message
    );
    // The position it suggests is safe.
    let y: f64 = low[0]
        .hint
        .split("\"position\":[0, ")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .unwrap()
        .parse()
        .unwrap();
    assert!(y < 0.8, "{}", low[0].hint);
    assert!(vertical(y).is_empty(), "{}", low[0].hint);
    assert!(vertical(0.5).is_empty());
}

#[test]
fn low_contrast_text_is_found_and_an_outline_or_a_box_makes_it_readable() {
    if !has_font() {
        return;
    }
    let dir = workspace("check-contrast");
    png(&dir, "white.png", 320, 180, [245, 245, 245]);
    let timeline = project(
        &dir,
        "",
        r#""white": {"path": "white.png"}"#,
        r##"{"id": "v1", "kind": "video", "clips": [{"id": "page", "asset": "white", "start": 0, "duration": 4}]},
            {"id": "t", "kind": "video", "clips": [
                {"id": "faint", "text": {"content": "Hello", "size": 0.15}, "start": 0, "duration": 1},
                {"id": "outlined", "text": {"content": "Hello", "size": 0.15, "outline": 0.1}, "start": 1, "duration": 1},
                {"id": "dark", "text": {"content": "Hello", "size": 0.15, "color": "#202020"}, "start": 2, "duration": 1},
                {"id": "boxed", "text": {"content": "Hello", "size": 0.15, "background": "#000000", "background_opacity": 0.8},
                 "start": 3, "duration": 1}]}"##,
        "",
    );
    let findings = found(&timeline, &only(&["low_contrast_text"]));
    assert_eq!(
        summary(&findings),
        [("low_contrast_text", "faint".into(), 0.0, 1.0)]
    );
    assert!(
        findings[0]
            .message
            .contains("(color #ffffff) has a contrast of 1.1:1"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0].hint.contains("outline_color #000000"),
        "{}",
        findings[0].hint
    );
    // Without looking at pictures there is nothing to judge it by.
    assert!(found(&timeline, &quick(&["low_contrast_text"])).is_empty());
}

#[test]
fn text_on_an_opaque_box_is_judged_against_the_box() {
    if !has_font() {
        return;
    }
    let dir = workspace("check-contrast-opaque");
    png(&dir, "white.png", 320, 180, [245, 245, 245]);
    let timeline = project(
        &dir,
        "",
        r#""white": {"path": "white.png"}"#,
        r##"{"id": "v1", "kind": "video", "clips": [{"id": "page", "asset": "white", "start": 0, "duration": 3}]},
            {"id": "t", "kind": "video", "clips": [
                {"id": "solid", "text": {"content": "Hello", "size": 0.15, "background": "#000000", "background_opacity": 1},
                 "start": 0, "duration": 1},
                {"id": "nearly", "text": {"content": "Hello", "size": 0.15, "background": "#000000", "background_opacity": 0.95},
                 "start": 1, "duration": 1},
                {"id": "lost", "text": {"content": "Hello", "size": 0.15, "background": "#ffffff", "background_opacity": 1},
                 "start": 2, "duration": 1}]}"##,
        "",
    );
    let findings = found(&timeline, &only(&["low_contrast_text"]));
    assert_eq!(
        summary(&findings),
        [("low_contrast_text", "lost".into(), 2.0, 3.0)]
    );
}

#[test]
fn jump_cuts_are_noted_and_replayed_source_is_a_warning() {
    let dir = workspace("check-jump");
    make_source(&dir.join("a.mp4"), 30, 90, 40, 2);
    let timeline = project(
        &dir,
        "",
        r#""a": {"path": "a.mp4"}"#,
        r#"{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "asset": "a", "start": 0, "in": 0, "duration": 1},
            {"id": "b", "asset": "a", "start": 1, "in": 1.2, "duration": 0.5},
            {"id": "c", "asset": "a", "start": 1.5, "in": 1.7, "duration": 0.5},
            {"id": "d", "asset": "a", "start": 2, "in": 2.0, "duration": 0.5},
            {"id": "e", "asset": "a", "start": 2.5, "in": 1.5, "duration": 0.3},
            {"id": "f", "asset": "a", "start": 2.8, "in": 1.5, "duration": 0.2}]}"#,
        "",
    );
    let findings = found(&timeline, &quick(&["jump_cut", "repeated_frames"]));
    assert_eq!(
        summary(&findings),
        [
            // 0.2 s of the recording left out between a and b.
            ("jump_cut", "b".into(), 1.0, 1.0),
            // c ends at 2.2 of the recording, d starts again at 2.0;
            // e goes back further, and f plays all of e again: replays on
            // purpose. b and c are one take.
            ("repeated_frames", "d".into(), 2.0, 2.2),
        ]
    );
    assert_eq!(findings[0].level, Level::Info);
    assert_eq!(findings[1].level, Level::Warning);
    assert!(
        findings[0].message.contains("0.200s of it left out"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[1]
            .hint
            .contains(r#"{"op":"trim","clip":"d","head":0.2,"ripple":true}"#),
        "{}",
        findings[1].hint
    );
}

#[test]
fn audio_cut_mid_word_gives_the_trim_to_the_word_edge() {
    let dir = workspace("check-mid-word");
    tone(&dir.join("voice.wav"), 4.0, 200.0, |_| 0.3);
    transcript(
        &dir,
        "voice.wav",
        &[
            ("hello", 0.5, 1.0),
            ("world", 1.0, 1.6),
            ("again", 2.0, 2.5),
        ],
    );
    let load = |fade: &str| {
        project(
            &dir,
            "",
            r#""voice": {"path": "voice.wav", "transcript": "voice.wav.transcript.json"}"#,
            &format!(
                r#"{{"id": "a1", "kind": "audio", "clips": [
                    {{"id": "a", "asset": "voice", "start": 0, "in": 0, "duration": 0.8{fade}}},
                    {{"id": "b", "asset": "voice", "start": 0.8, "in": 2.0, "duration": 1.0}}]}}"#
            ),
            "",
        )
    };
    let findings = found(&load(""), &quick(&["audio_cut_mid_word"]));
    // b starts exactly where "again" starts: no finding there.
    assert_eq!(
        summary(&findings),
        [("audio_cut_mid_word", "a".into(), 0.5, 0.8)]
    );
    assert!(
        findings[0].message.contains(
            r#"ends in the middle of the word "hello" (0.500-1.000 in voice, cut at 0.800)"#
        ),
        "{}",
        findings[0].message
    );
    // Closer to the word's end: take the rest of it in.
    assert!(
        findings[0]
            .hint
            .contains(r#"{"op":"trim","clip":"a","tail":-0.2,"ripple":true}"#),
        "{}",
        findings[0].hint
    );
    // A fade softens the cut.
    assert!(
        found(
            &load(r#", "fade_out": 0.1"#),
            &quick(&["audio_cut_mid_word"])
        )
        .is_empty()
    );
}

#[test]
fn abrupt_audio_hears_sound_that_starts_or_stops_dead() {
    let dir = workspace("check-abrupt");
    tone(&dir.join("tone.wav"), 4.0, 300.0, |_| 0.5);
    wav(&dir.join("hiss.wav"), 4.0, noise(0.3), noise(0.3));
    let cosine = |t: f64| 0.5 * (2.0 * PI * 1000.0 * t).cos();
    wav(&dir.join("high.wav"), 4.0, cosine, cosine);
    let load = |clips: &str| {
        project(
            &dir,
            "",
            r#""tone": {"path": "tone.wav"}, "hiss": {"path": "hiss.wav"}, "high": {"path": "high.wav"}"#,
            &format!(r#"{{"id": "a1", "kind": "audio", "clips": [{clips}]}}"#),
            "",
        )
    };
    let check = |clips: &str| found(&load(clips), &only(&["abrupt_audio"]));

    let findings = check(
        r#"{"id": "s", "asset": "tone", "start": 1, "in": 0.5, "duration": 1},
           {"id": "t", "asset": "tone", "start": 2.5, "in": 0.5, "duration": 1, "fade_in": 0.03}"#,
    );
    // s starts out of silence and stops dead into it; t fades in, and where
    // the video ends a player stops anyway.
    assert_eq!(
        summary(&findings),
        [
            ("abrupt_audio", "s".into(), 1.0, 1.01),
            ("abrupt_audio", "s".into(), 1.99, 2.0),
        ]
    );
    assert!(
        findings[0]
            .message
            .contains("clip s's sound starts without a fade"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0]
            .hint
            .contains(r#"{"op":"set","clip":"s","fields":{"fade_in":0.03}}"#),
        "{}",
        findings[0].hint
    );

    // One cut between two loud clips is one finding, about both: the tone
    // stops on 0 and the other starts on its peak.
    let findings = check(
        r#"{"id": "u", "asset": "tone", "start": 1, "in": 0.5, "duration": 1, "fade_in": 0.03},
           {"id": "v", "asset": "high", "start": 2, "in": 0.5, "duration": 1, "fade_out": 0.03}"#,
    );
    assert_eq!(
        summary(&findings),
        [("abrupt_audio", "v".into(), 2.0, 2.01)]
    );
    assert!(
        findings[0]
            .message
            .starts_with("the sound changes at the cut u|v without a fade"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0]
            .hint
            .contains(r#"{"op":"set","clip":"v","fields":{"audio.crossfade":0.02}}"#),
        "{}",
        findings[0].hint
    );

    // Faded at both ends: nothing to hear.
    assert!(
        check(r#"{"id": "s", "asset": "tone", "start": 1, "in": 0.5, "duration": 1, "fade_in": 0.03, "fade_out": 0.03}"#)
            .is_empty()
    );
    // A jump cut inside one recording of noisy sound, as in speech, does
    // not click.
    assert!(
        check(
            r#"{"id": "j1", "asset": "hiss", "start": 0, "in": 0, "duration": 1},
               {"id": "j2", "asset": "hiss", "start": 1, "in": 1.37, "duration": 1, "fade_out": 0.05}"#
        )
        .is_empty()
    );
}

#[test]
fn music_over_voice_wants_the_voice_well_above_other_tracks() {
    let dir = workspace("check-over-voice");
    tone(&dir.join("voice.wav"), 4.0, 200.0, |_| 0.3);
    tone(&dir.join("music.wav"), 4.0, 1000.0, |_| 0.2);
    let words: Vec<(String, f64, f64)> = (0..9)
        .map(|n| (format!("w{n}"), 0.2 + n as f64 * 0.4, 0.5 + n as f64 * 0.4))
        .collect();
    let words: Vec<(&str, f64, f64)> = words.iter().map(|(w, a, b)| (w.as_str(), *a, *b)).collect();
    transcript(&dir, "voice.wav", &words);
    let load = |music: &str, duck: &str| {
        project(
            &dir,
            "",
            r#""voice": {"path": "voice.wav", "transcript": "voice.wav.transcript.json"}, "music": {"path": "music.wav"}"#,
            &format!(
                r#"{{"id": "v", "kind": "audio", "clips": [{{"id": "talk", "asset": "voice", "start": 0, "duration": 4}}]}},
                   {{"id": "m", "kind": "audio"{duck}, "clips": [{{"id": "song", "asset": "music", "start": 0, "duration": 4{music}}}]}}"#
            ),
            "",
        )
    };
    let findings = found(&load("", ""), &only(&["music_over_voice"]));
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].track.as_deref(), Some("m"));
    assert!((findings[0].start - 0.2).abs() < 0.04, "{:?}", findings[0]);
    assert!((findings[0].end - 3.7).abs() < 0.04, "{:?}", findings[0]);
    // 0.3 against 0.2 is 3.5 dB.
    assert!(
        findings[0]
            .message
            .contains("only 3.5 dB under the speech on track v"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0]
            .hint
            .contains(r#"{"op":"set_track","track":"m","fields":{"duck":{"under":["v"]}}}"#),
        "{}",
        findings[0].hint
    );
    // Ducked, or 12 dB lower: clear.
    assert!(
        found(
            &load("", r#", "duck": {"under": ["v"]}"#),
            &only(&["music_over_voice"])
        )
        .is_empty()
    );
    assert!(
        found(
            &load(r#", "gain_db": -12"#, ""),
            &only(&["music_over_voice"])
        )
        .is_empty()
    );
}

#[test]
fn loudness_is_reported_only_without_a_target() {
    let dir = workspace("check-loudness");
    tone(&dir.join("quiet.wav"), 4.0, 1000.0, |_| 0.01);
    tone(&dir.join("fine.wav"), 4.0, 1000.0, |_| 0.2);
    let load = |asset: &str, output: &str| {
        project(
            &dir,
            output,
            r#""quiet": {"path": "quiet.wav"}, "fine": {"path": "fine.wav"}"#,
            &format!(
                r#"{{"id": "a", "kind": "audio", "clips": [{{"id": "c", "asset": "{asset}", "start": 0, "duration": 4}}]}}"#
            ),
            "",
        )
    };
    let findings = found(&load("quiet", ""), &only(&["loudness"]));
    assert_eq!(summary(&findings), [("loudness", String::new(), 0.0, 4.0)]);
    assert!(
        findings[0].message.contains("too quiet"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0]
            .hint
            .contains(r#"{"op":"set_output","fields":{"loudness":-14}}"#),
        "{}",
        findings[0].hint
    );
    assert!(found(&load("quiet", r#", "loudness": -14"#), &only(&["loudness"])).is_empty());
    assert!(found(&load("fine", ""), &only(&["loudness"])).is_empty());
    // A part of the timeline says nothing about the whole.
    let part = CheckOptions {
        frames: Some(0..60),
        ..only(&["loudness"])
    };
    assert!(found(&load("quiet", ""), &part).is_empty());
}

#[test]
fn mono_side_finds_a_microphone_on_one_channel() {
    let dir = workspace("check-mono-side");
    wav(&dir.join("left.wav"), 2.0, sine(300.0, 0.3), |_| 0.0);
    wav(&dir.join("right.wav"), 2.0, |_| 0.0, sine(300.0, 0.3));
    tone(&dir.join("both.wav"), 2.0, 300.0, |_| 0.3);
    let load = |asset: &str, audio: &str| {
        project(
            &dir,
            "",
            r#""left": {"path": "left.wav"}, "right": {"path": "right.wav"}, "both": {"path": "both.wav"}"#,
            &format!(
                r#"{{"id": "a", "kind": "audio", "clips": [{{"id": "mic", "asset": "{asset}", "start": 0, "duration": 2{audio}}}]}}"#
            ),
            "",
        )
    };
    let findings = found(&load("left", ""), &only(&["mono_side"]));
    assert_eq!(summary(&findings), [("mono_side", "mic".into(), 0.0, 2.0)]);
    assert!(
        findings[0]
            .message
            .contains("sound on its left channel only"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0]
            .hint
            .contains(r#"{"op":"set","clip":"mic","fields":{"audio":{"channels":"left"}}}"#),
        "{}",
        findings[0].hint
    );
    let right = found(&load("right", ""), &only(&["mono_side"]));
    assert!(
        right[0].hint.contains(r#""channels":"right""#),
        "{}",
        right[0].hint
    );
    assert!(
        found(
            &load("left", r#", "audio": {"channels": "left"}"#),
            &only(&["mono_side"])
        )
        .is_empty()
    );
    assert!(found(&load("both", ""), &only(&["mono_side"])).is_empty());
}

#[test]
fn hygiene_notes_unused_assets_and_compositions_and_lost_markers() {
    let dir = workspace("check-hygiene");
    tone(&dir.join("voice.wav"), 4.0, 300.0, |_| 0.3);
    png(&dir, "spare.png", 32, 18, [0, 0, 0]);
    let timeline = project(
        &dir,
        "",
        r#""voice": {"path": "voice.wav"}, "spare": {"path": "spare.png"}"#,
        r#"{"id": "a", "kind": "audio", "clips": [
            {"id": "talk", "asset": "voice", "start": 0, "in": 1, "duration": 2,
             "markers": [{"id": "early", "at": 0.5}, {"id": "kept", "at": 1.5}]}]}"#,
        r##", "markers": [{"id": "outro", "at": 10}, {"id": "end", "at": 2}],
           "compositions": {"lower": {"tracks": [{"id": "l1", "kind": "video", "clips": [
               {"id": "band", "shape": {"size": [1, 0.2]}, "start": 0, "duration": 1}]}]}}"##,
    );
    let codes = [
        "unused_asset",
        "unused_composition",
        "marker_past_end",
        "hidden_marker",
    ];
    let findings = found(&timeline, &quick(&codes));
    let mut seen: Vec<(&str, &str)> = findings
        .iter()
        .map(|f| (f.code, f.message.as_str()))
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        [
            (
                "hidden_marker",
                "marker early is trimmed away from clip talk"
            ),
            (
                "marker_past_end",
                "marker outro at 10.000 is past the end of the timeline (2.000)"
            ),
            ("unused_asset", "asset spare is not played by any clip"),
            (
                "unused_composition",
                "composition lower is not played by any clip"
            ),
        ]
    );
    assert!(findings.iter().all(|f| f.level == Level::Info));
    // They are about the project, not a stretch of it.
    let part = CheckOptions {
        frames: Some(0..30),
        ..quick(&codes)
    };
    assert!(found(&timeline, &part).is_empty());
}

#[test]
fn offbeat_cut_notes_a_cut_that_just_misses_the_marked_beats() {
    let dir = workspace("check-offbeat");
    png(&dir, "a.png", 320, 180, [90, 120, 150]);
    tone(&dir.join("music.wav"), 8.0, 300.0, |_| 0.1);
    let markers: Vec<String> = (1..=8)
        .map(|n| format!(r#"{{"id": "bar_{n}", "at": {}}}"#, n as f64 - 0.5))
        .collect();
    let load = |cuts: &[f64]| {
        let mut clips = Vec::new();
        let mut start = 0.0;
        for (n, &cut) in cuts.iter().chain([&6.0]).enumerate() {
            clips.push(format!(
                r#"{{"id": "p{n}", "asset": "a", "start": {start}, "duration": {}}}"#,
                cut - start
            ));
            start = cut;
        }
        project(
            &dir,
            "",
            r#""a": {"path": "a.png"}, "music": {"path": "music.wav"}"#,
            &format!(
                r#"{{"id": "v1", "kind": "video", "clips": [{}]}},
                   {{"id": "m", "kind": "audio", "clips": [{{"id": "song", "asset": "music", "start": 0, "duration": 6,
                     "markers": [{}]}}]}}"#,
                clips.join(", "),
                markers.join(", ")
            ),
            "",
        )
    };
    // On the beat at 1.5 and 2.5; 0.1 s late at 3.6; far off at 4.0.
    let findings = found(&load(&[1.5, 2.5, 3.6, 4.0]), &quick(&["offbeat_cut"]));
    assert_eq!(summary(&findings), [("offbeat_cut", "p3".into(), 3.6, 3.6)]);
    assert_eq!(findings[0].level, Level::Info);
    assert!(
        findings[0]
            .message
            .contains("the cut p2|p3 at 3.600 is 0.100s after the beat bar_4"),
        "{}",
        findings[0].message
    );
    assert!(
        findings[0]
            .hint
            .contains(r#"{"op":"snap","track":"v1","of":"song","clips":["p3"]}"#),
        "{}",
        findings[0].hint
    );
    // A track not cut to the beat is left alone.
    assert!(found(&load(&[1.5, 3.6, 4.0]), &quick(&["offbeat_cut"])).is_empty());
}

#[test]
fn check_ignore_is_edited_like_a_note_and_leaves_the_cache_alone() {
    let dir = workspace("check-ignore-cache");
    make_clip(
        &dir.join("a.mp4"),
        30,
        60,
        &options(),
        |n| (40 + n) as u8,
        |_| 0.3,
    );
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        r#"{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
            "assets": {"a": {"path": "a.mp4"}},
            "tracks": [{"id": "v1", "kind": "video", "clips": [
                {"id": "one", "asset": "a", "start": 0, "in": 0, "duration": 1},
                {"id": "two", "asset": "a", "start": 1, "in": 1.1, "duration": 0.9}]}]}"#,
    )
    .unwrap();
    let cached = RenderOptions {
        encode: options(),
        reencode_all: true,
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let output = dir.join("out.mp4");
    let render =
        || dukcut_engine::render(&dukcut_engine::load(&path).unwrap(), &output, &cached).unwrap();
    let first = render();
    assert_eq!(first.cached, 0);
    let notes = |timeline: &Timeline| {
        found(timeline, &quick(&["jump_cut"]))
            .iter()
            .map(|f| f.code)
            .collect::<Vec<_>>()
    };
    assert_eq!(notes(&dukcut_engine::load(&path).unwrap()), ["jump_cut"]);

    let mut project = dukcut_engine::read(&path).unwrap();
    let op: Op = serde_json::from_str(
        r#"{"op": "set_project", "fields": {"check": {"ignore": ["jump_cut:two"]}}}"#,
    )
    .unwrap();
    let before = project.clone();
    apply(&mut project, &op).unwrap();
    assert_eq!(
        dukcut_core::diff::diff(&before, &project),
        ["~ project check ignores nothing -> jump_cut:two"]
    );
    std::fs::write(&path, project.to_json()).unwrap();
    assert!(notes(&dukcut_engine::load(&path).unwrap()).is_empty());
    let second = render();
    assert_eq!(
        (second.frames, second.cached),
        (first.frames, first.frames),
        "what check ignores changes no piece"
    );
    let bad: Op =
        serde_json::from_str(r#"{"op": "set_project", "fields": {"check": {"skip": []}}}"#)
            .unwrap();
    assert!(apply(&mut project, &bad).is_err());
}

#[test]
fn a_well_made_project_has_nothing_to_report() {
    if !has_font() {
        return;
    }
    let dir = workspace("check-clean");
    make_clip(&dir.join("talk.mp4"), 30, 150, &options(), |_| 120, |_| 0.3);
    transcript(
        &dir,
        "talk.mp4",
        &[
            ("Welcome", 0.2, 0.6),
            ("to", 0.7, 0.9),
            ("the", 1.0, 1.2),
            ("show.", 1.3, 1.8),
            ("Today", 2.6, 3.0),
            ("we", 3.1, 3.3),
            ("talk.", 3.4, 3.8),
        ],
    );
    tone(&dir.join("music.wav"), 5.0, 440.0, |_| 0.2);
    let timeline = project(
        &dir,
        r#", "loudness": -14"#,
        r#""talk": {"path": "talk.mp4", "transcript": "talk.mp4.transcript.json"}, "music": {"path": "music.wav"}"#,
        r##"{"id": "v1", "kind": "video", "clips": [
                {"id": "c1", "asset": "talk", "start": 0, "in": 0, "duration": 2, "fade_in": 0.3},
                {"id": "c2", "asset": "talk", "start": 2, "in": 2.5, "duration": 1.5, "fade_out": 0.3,
                 "transition": {"kind": "dissolve", "duration": 0.4}}]},
            {"id": "titles", "kind": "video", "clips": [
                {"id": "title", "text": {"content": "Welcome", "size": 0.08, "outline": 0.1},
                 "start": 0.3, "duration": 1.5, "position": [0, -0.5], "fade_in": 0.2}]},
            {"id": "subs", "kind": "video", "clips": [
                {"id": "cap", "start": 2.1, "duration": 1.3, "position": [0, 0.6],
                 "text": {"size": 0.07, "outline": 0.12, "karaoke": {},
                          "words": [{"text": "Today", "start": 0.5, "end": 0.9},
                                    {"text": "we", "start": 0.9, "end": 1.1},
                                    {"text": "talk.", "start": 1.1, "end": 1.3}]}}]},
            {"id": "m", "kind": "audio", "duck": {"under": ["v1"]}, "clips": [
                {"id": "song", "asset": "music", "start": 0, "duration": 3.5, "gain_db": -14,
                 "fade_in": 0.5, "fade_out": 0.5}]}"##,
        "",
    );
    let report = inspect(&timeline, &CheckOptions::default()).unwrap();
    assert_eq!(report.findings, [], "{:#?}", report.findings);
    assert_eq!(report.ignored, 0);
}

/// The entries of `.dukcut/check` that the last check used, by key.
fn used_by_last_check(folder: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(folder.join("measured.json")).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&text).unwrap();
    let run = &stored["run"];
    let mut keys: Vec<String> = stored["entries"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, entry)| &entry["run"] == run)
        .map(|(key, _)| key.clone())
        .collect();
    keys.sort();
    keys
}

#[test]
fn what_pictures_showed_is_kept_and_found_again_where_an_edit_moved_it() {
    let dir = workspace("check-memo");
    // Bright, then black from 4 s to 6 s, then bright again.
    make_clip(
        &dir.join("a.mp4"),
        30,
        270,
        &options(),
        |n| if (120..180).contains(&n) { 16 } else { 150 },
        |_| 0.5,
    );
    png(&dir, "white.png", 320, 180, [245, 245, 245]);
    let text = match has_font() {
        true => {
            r#",{"id": "t", "kind": "video", "clips": [
                {"id": "faint", "text": {"content": "Hello", "size": 0.15}, "start": 0.5, "duration": 1}]}"#
        }
        false => "",
    };
    // `head` seconds trimmed off the first clip, and what follows moved
    // up to it, as a ripple trim leaves it.
    let edited = |head: f64| {
        project(
            &dir,
            "",
            r#""a": {"path": "a.mp4"}, "white": {"path": "white.png"}"#,
            &format!(
                r#"{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "page", "asset": "white", "start": 0, "duration": 2}},
                    {{"id": "one", "asset": "a", "start": 2, "in": {head}, "duration": {}}},
                    {{"id": "two", "asset": "a", "start": {}, "in": 3, "duration": 6}}]}}{text}"#,
                3.0 - head,
                5.0 - head
            ),
            "",
        )
    };
    let folder = dir.join(".dukcut").join("check");
    let _ = std::fs::remove_dir_all(&folder);
    let with = |cache: bool| CheckOptions {
        audio: false,
        cache: cache.then(|| folder.clone()),
        ..only(&["black", "low_contrast_text"])
    };

    let timeline = edited(0.0);
    let fresh = found(&timeline, &with(false));
    let mut expected = vec![("black", String::new(), 6.0, 8.0)];
    if has_font() {
        expected.insert(0, ("low_contrast_text", "faint".into(), 0.5, 1.5));
    }
    assert_eq!(summary(&fresh), expected);
    assert!(!folder.exists(), "nothing is kept without a cache");
    assert_eq!(found(&timeline, &with(true)), fresh, "measured and kept");
    let first = used_by_last_check(&folder);
    assert!(!first.is_empty());
    assert_eq!(found(&timeline, &with(true)), fresh, "found again");
    assert_eq!(used_by_last_check(&folder), first);

    // Damaged entries are measured again, never believed.
    let file = folder.join("measured.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let damaged = text.replace("{\"luma\":16}", "{\"luma\":150}");
    assert_ne!(damaged, text);
    std::fs::write(&file, damaged).unwrap();
    assert_eq!(found(&timeline, &with(true)), fresh, "damaged");
    std::fs::write(&file, "not json").unwrap();
    assert_eq!(found(&timeline, &with(true)), fresh, "unreadable");

    // A ripple trim moves the frames after it: they are found where they
    // went, and the findings are those of a check without the cache.
    let trimmed = edited(0.5);
    let fresh = found(&trimmed, &with(false));
    assert_eq!(summary(&fresh)[if has_font() { 1 } else { 0 }].2, 5.5);
    assert_eq!(found(&trimmed, &with(true)), fresh, "after the trim");
    let kept = used_by_last_check(&folder);
    let again = kept.iter().filter(|key| first.contains(key)).count();
    assert!(
        again * 3 >= kept.len() * 2,
        "{again} of {} frames were drawn before",
        kept.len()
    );
}
