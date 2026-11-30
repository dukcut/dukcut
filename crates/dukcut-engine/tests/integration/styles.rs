//! Text styles: a clip that uses one looks, and is cached, exactly like
//! the same clip with the style's fields written out, and a change of the
//! style changes only the clips that use it.

use crate::common;

use std::path::{Path, PathBuf};

use common::{has_font, options, workspace};
use dukcut_core::edit::{Op, apply};
use dukcut_core::project::CheckRule;
use dukcut_engine::check::{CheckOptions, Level, inspect};
use dukcut_engine::{RenderOptions, stills};

/// A project of two text clips, `first` (0-2 s) and `second` (2-4 s), on
/// two tracks, at 10 fps.
fn write(dir: &Path, styles: &str, first: &str, second: &str) -> PathBuf {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 10, "background": "#000000"}},
            "styles": {styles},
            "tracks": [
                {{"id": "a", "kind": "video", "clips": [
                    {{"id": "first", "start": 0, "duration": 2, "text": {first}}}]}},
                {{"id": "b", "kind": "video", "clips": [
                    {{"id": "second", "start": 2, "duration": 2, "text": {second}}}]}}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

const STYLES: &str = r##"{"cap": {"size": 0.2, "color": "#ffd400", "outline": 0.1},
                          "title": {"size": 0.15, "background": "#2040c0"}}"##;

fn styled(dir: &Path) -> PathBuf {
    write(
        dir,
        STYLES,
        r#"{"style": "cap", "content": "Hi"}"#,
        r##"{"style": "title", "content": "Yo", "color": "#00ff00"}"##,
    )
}

fn inline(dir: &Path) -> PathBuf {
    write(
        dir,
        "{}",
        r##"{"content": "Hi", "size": 0.2, "color": "#ffd400", "outline": 0.1}"##,
        r##"{"content": "Yo", "size": 0.15, "background": "#2040c0", "color": "#00ff00"}"##,
    )
}

fn frame(path: &Path, frame: i64) -> dukcut_engine::image::Image {
    stills::frame(&dukcut_engine::load(path).unwrap(), frame, None).unwrap()
}

#[test]
fn a_styled_clip_is_drawn_like_its_fields_written_out() {
    if !has_font() {
        return;
    }
    let (one, two) = (workspace("styles-styled"), workspace("styles-inline"));
    let (styled, inline) = (styled(&one), inline(&two));
    for at in [5, 25] {
        assert!(frame(&styled, at) == frame(&inline, at), "frame {at}");
    }
    // Another size in the style draws another picture.
    let mut project = dukcut_engine::read(&styled).unwrap();
    let op: Op =
        serde_json::from_str(r#"{"op": "set_style", "style": "cap", "fields": {"size": 0.1}}"#)
            .unwrap();
    apply(&mut project, &op).unwrap();
    std::fs::write(&styled, project.to_json()).unwrap();
    assert!(frame(&styled, 5) != frame(&inline, 5));
    assert!(
        frame(&styled, 25) == frame(&inline, 25),
        "the other style's clip"
    );
}

#[test]
fn a_style_change_encodes_again_only_the_pieces_of_its_clips() {
    if !has_font() {
        return;
    }
    let dir = workspace("styles-cache");
    let path = styled(&dir);
    let output = dir.join("out.mp4");
    let cached = RenderOptions {
        encode: options(),
        reencode_all: true,
        cache: Some(dir.join("cache")),
        ..Default::default()
    };
    let render = |path: &Path| {
        dukcut_engine::render(&dukcut_engine::load(path).unwrap(), &output, &cached).unwrap()
    };
    let first = render(&path);
    assert_eq!((first.frames, first.cached), (40, 0));

    // The same clips with the fields written out are the same pieces.
    let other = workspace("styles-cache-inline");
    let same = render(&inline(&other));
    assert_eq!(same.cached, same.frames, "inline text shares the pieces");

    let mut project = dukcut_engine::read(&path).unwrap();
    let op: Op = serde_json::from_str(
        r##"{"op": "set_style", "style": "cap", "fields": {"color": "#ff00ff"}}"##,
    )
    .unwrap();
    apply(&mut project, &op).unwrap();
    std::fs::write(&path, project.to_json()).unwrap();
    let again = render(&path);
    assert_eq!(
        again.frames - again.cached,
        20,
        "only the two seconds that show the clip using cap are encoded again"
    );
}

#[test]
fn a_style_no_clip_uses_is_noted() {
    let dir = workspace("styles-unused");
    let path = write(
        &dir,
        r#"{"cap": {"size": 0.1}, "spare": {"outline": 0.1}}"#,
        r#"{"style": "cap", "content": "Hi"}"#,
        r#"{"content": "Yo"}"#,
    );
    let options = CheckOptions {
        only: Some(vec![CheckRule::UnusedStyle]),
        pictures: false,
        audio: false,
        ..Default::default()
    };
    let findings = inspect(&dukcut_engine::load(&path).unwrap(), &options)
        .unwrap()
        .findings;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, "unused_style");
    assert_eq!(
        findings[0].message,
        "style spare is not used by any text clip"
    );
    assert_eq!(findings[0].level, Level::Info);
    assert!(findings[0].hint.contains("remove_style"));
}
