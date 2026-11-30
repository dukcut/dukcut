//! Fonts named by family: the same pixels as the file they name, the
//! project's own fonts before the installed ones, and `check` saying when
//! a name finds nothing or only a neighbour of what it asks for.

use crate::common;

use std::path::{Path, PathBuf};

use common::workspace;
use dukcut_core::project::CheckRule;
use dukcut_engine::check::{CheckOptions, check};
use dukcut_engine::fonts::{self, Lookup};
use dukcut_engine::image::Image;
use dukcut_engine::stills;

/// A 64×36 project with one text clip whose font is `font` (JSON).
fn write(dir: &Path, font: &str, fonts: &str) -> PathBuf {
    let json = format!(
        r##"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 10, "background": "#000000"}},
            "fonts": [{fonts}],
            "tracks": [{{"id": "v", "kind": "video", "clips": [
              {{"id": "t", "start": 0, "duration": 1, "text": {{"content": "Ag", "size": 0.6, "font": {font}}}}}]}}]}}"##
    );
    let path = dir.join("project.json");
    std::fs::write(&path, json).unwrap();
    path
}

fn frame(path: &Path) -> Image {
    stills::frame(&dukcut_engine::load(path).unwrap(), 0, None).unwrap()
}

fn findings(path: &Path) -> Vec<(&'static str, String)> {
    let options = CheckOptions {
        pictures: false,
        audio: false,
        only: Some(vec![CheckRule::FontNotFound, CheckRule::FontSubstituted]),
        ..Default::default()
    };
    check(&dukcut_engine::load(path).unwrap(), &options)
        .unwrap()
        .into_iter()
        .map(|finding| (finding.code, finding.message))
        .collect()
}

/// The installed file of DejaVu Sans `style`, which CI installs.
fn dejavu(style: &str) -> Option<PathBuf> {
    match fonts::find(&format!("DejaVu Sans {style}"), &[]) {
        Lookup::Found(found) if found.missing.is_empty() => Some(found.face.path),
        _ => None,
    }
}

#[test]
fn a_font_named_by_family_draws_as_its_file_and_project_fonts_come_first() {
    let (Some(regular), Some(bold)) = (dejavu("Regular"), dejavu("Bold")) else {
        eprintln!("skipped: DejaVu Sans and DejaVu Sans Bold are not installed");
        return;
    };
    let dir = workspace("fonts-named");
    let picture = |font: &str| frame(&write(&dir, font, ""));
    let by_path = picture(&format!("{:?}", regular.display().to_string()));
    let bold_by_path = picture(&format!("{:?}", bold.display().to_string()));
    assert!(by_path != bold_by_path);
    assert!(picture(r#""DejaVu Sans""#) == by_path);
    assert!(picture(r#""dejavu sans regular""#) == by_path);
    assert!(picture(r#""DejaVu Sans Bold""#) == bold_by_path);
    assert!(picture(r#""DejaVu Sans 700""#) == bold_by_path);
    assert!(picture(r#""DejaVuSans-Bold""#) == bold_by_path);
    assert!(findings(&write(&dir, r#""DejaVu Sans Bold""#, "")).is_empty());

    // A name no font has: drawn with the default font, and check names
    // the family that was meant.
    let typo = write(&dir, r#""DejaVu Sanz Bold""#, "");
    frame(&typo);
    let found = findings(&typo);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "font_not_found");
    assert!(
        found[0].1.contains("close names: DejaVu Sans"),
        "{}",
        found[0].1
    );

    // The project's `fonts` folder holds the regular face alone: the
    // family is matched there, so Bold finds the regular face, not the
    // installed Bold, and check says so.
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    let local = dir.join("fonts").join("Mine.ttf");
    std::fs::copy(&regular, &local).unwrap();
    let path = write(&dir, r#""DejaVu Sans Bold""#, "");
    let Lookup::Found(found) = fonts::find(
        "DejaVu Sans Bold",
        &dukcut_core::font_dirs(&dukcut_engine::read(&path).unwrap(), &dir),
    ) else {
        panic!("not found");
    };
    assert_eq!(found.face.path, local);
    assert!(found.face.project);
    assert!(frame(&path) == by_path);
    let found = findings(&path);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "font_substituted");
    assert!(
        found[0].1.contains("has no weight 700 (Bold)"),
        "{}",
        found[0].1
    );
    assert!(found[0].1.contains("Mine.ttf"), "{}", found[0].1);

    // A folder of the project's `fonts` list, elsewhere, is searched too.
    let shared = workspace("fonts-shared");
    std::fs::copy(&bold, shared.join("Shared-Bold.ttf")).unwrap();
    std::fs::remove_dir_all(dir.join("fonts")).unwrap();
    let listed = write(&dir, r#""DejaVu Sans Bold""#, r#""../fonts-shared""#);
    let Lookup::Found(found) = fonts::find(
        "DejaVu Sans Bold",
        &dukcut_core::font_dirs(&dukcut_engine::read(&listed).unwrap(), &dir),
    ) else {
        panic!("not found");
    };
    assert_eq!(found.face.path, dir.join("../fonts-shared/Shared-Bold.ttf"));
    assert!(frame(&listed) == bold_by_path);
}
